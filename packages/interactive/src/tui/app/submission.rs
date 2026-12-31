use super::{
    App, Check, Dialog, Draft, Request, Submission, Task,
    paths::{cloud_parent, cloud_resolve},
};
use crate::protocol::{Action, Decision, Operation, PLAN_PAGE, Plan, PlanRow, Write};

// 自动提交前核对每一行，尤其不能用搜索结果的临时标识替代真实对象标识。
fn matches_selection(draft: &Draft, offset: usize, rows: &[PlanRow]) -> bool {
    if draft.op == Operation::Mkdir {
        return matches!(rows, [row] if row.target == draft.target && row.source.dir);
    }
    let Some(sources) = draft.sources.get(offset..offset + rows.len()) else {
        return false;
    };
    sources.iter().zip(rows).all(|(source, row)| {
        let target = match draft.op {
            Operation::Rename => cloud_resolve(&cloud_parent(&source.path), &draft.target),
            Operation::SaveShare | Operation::Copy | Operation::Move => {
                cloud_resolve(&draft.target, &source.name)
            }
            _ => return false,
        };
        !row.source.id.is_empty()
            && !row.source.id.starts_with("search:")
            && (source.id.starts_with("search:") || source.id == row.source.id)
            && source.path == row.source.path
            && source.name == row.source.name
            && source.dir == row.source.dir
            && source.size == row.source.size
            && source.modified == row.source.modified
            && target == row.target
    })
}

fn applicable(rows: &[PlanRow]) -> bool {
    rows.iter()
        .all(|row| row.decision == Decision::Apply && row.choices.contains(&Decision::Apply))
}

fn submitted_notice(dialog: &Dialog) -> Option<String> {
    let (op, count) = match dialog {
        Dialog::Review {
            draft,
            summary,
            conflict_task: None,
            ..
        } => (&draft.op, summary.as_ref().map(|s| s.2)),
        Dialog::Checking(check) => (&check.draft.op, None),
        _ => return None,
    };
    let name = match op {
        Operation::Upload => "上传",
        Operation::Download => "下载",
        Operation::SaveShare => "转存",
        Operation::Copy => "复制",
        Operation::Move => "移动",
        Operation::Rename => "重命名",
        Operation::Mkdir => "新建文件夹",
        Operation::Purge => return None,
        Operation::Remove => "移入回收站",
        Operation::Restore => "还原",
        Operation::Sync(_) => "同步",
    };
    Some(match count {
        Some(0) if matches!(op, Operation::Upload | Operation::Download) => format!("无需{name}"),
        Some(n) if matches!(op, Operation::Upload | Operation::Download) => {
            format!("已提交 {n} 个{name}任务")
        }
        _ => format!("已提交{name}任务"),
    })
}

impl Check {
    pub(super) fn request(&self) -> Request {
        match (&self.editing, &self.conflict, &self.draft.op) {
            (Some(id), _, Operation::Sync(spec)) => Request::PrepareRuleEdit {
                id: id.clone(),
                spec: spec.clone(),
            },
            (_, Some(task), _) => Request::PrepareConflict { task: task.clone() },
            _ => Request::Prepare(self.draft.clone()),
        }
    }
}

impl App {
    pub(super) fn reset_submission(&mut self) {
        self.cancelling = false;
        self.submitting = None;
        self.dialog_error = None;
    }

    pub(super) fn prepare(&mut self, draft: Draft) {
        self.start_check(draft, None, false);
    }

    pub(super) fn prepare_conflict(&mut self, task: Task) {
        self.start_check(
            Draft {
                op: task.op,
                sources: Vec::new(),
                target: task.target,
            },
            Some(task.id),
            true,
        );
    }

    // 重新检查后仍需用户查看新范围，不能沿用旧决策或自动提交。
    pub(super) fn recheck_review(&mut self) {
        let Some(Dialog::Review {
            draft,
            plan,
            conflict_task,
            ..
        }) = self.dialogs.pop()
        else {
            return;
        };
        self.outgoing.push(Request::Discard(plan.id));
        self.start_check(draft, conflict_task, true);
    }

    fn start_check(&mut self, draft: Draft, conflict: Option<String>, review_only: bool) {
        if !self.ready() || self.cancelling {
            let text = "请等待连接或上一次取消完成后重试";
            if self.dialogs.is_empty() {
                self.notify(super::NoticeKind::Warning, text);
            } else {
                self.message = text.into();
            }
            return;
        }
        self.dialogs.push(Dialog::Checking(Box::new(Check {
            draft,
            conflict,
            editing: None,
            error: None,
            verifying: None,
            review_only,
        })));
        self.retry_check();
    }

    pub(super) fn retry_check(&mut self) {
        let Some(Dialog::Checking(check)) = self.dialogs.last_mut() else {
            return;
        };
        check.error = None;
        self.dialog_error = None;
        self.message.clear();
        if let Some(p) = self.share.as_ref().filter(|p| p.browsing())
            && matches!(check.draft.op, Operation::Download | Operation::SaveShare)
        {
            self.outgoing.push(Request::PrepareShare {
                draft: check.draft.clone(),
                access: crate::protocol::share::Access {
                    input: p.input.clone(),
                    code: (!p.code.is_empty()).then(|| p.code.clone()),
                },
            })
        } else {
            self.outgoing.push(check.request());
        }
    }

    pub(super) fn check_failed(&mut self, message: String) {
        if let Some(Dialog::Review { loading, .. }) = self.dialogs.last_mut()
            && loading.take().is_some()
        {
            self.dialog_error = Some(message);
            return;
        }
        if self.dialogs.is_empty() && self.ready() {
            self.notify(super::NoticeKind::Error, message);
            return;
        }
        self.message = message.clone();
        if let Some(Dialog::Checking(check)) = self.dialogs.last_mut() {
            if let Some((plan, _)) = check.verifying.take() {
                self.outgoing.push(Request::Discard(plan.id));
            }
            // 选择器和名称输入框留在检查页下面，失败后可以直接修改并重试。
            check.error = Some(message);
            if !matches!(check.draft.op, Operation::Sync(_)) && self.dialogs.len() > 1 {
                self.dialogs.pop();
            }
        }
    }

    fn reject_plan(&mut self, plan: Plan) {
        self.outgoing.push(Request::Discard(plan.id));
        self.check_failed("预览范围不完整或条目已变化，请刷新后重试".into());
    }

    pub(super) fn preview_ready(&mut self, plan: Plan) {
        let Some(Dialog::Checking(check)) = self.dialogs.last() else {
            self.outgoing.push(Request::Discard(plan.id));
            return;
        };
        if !self.ready()
            || self.submitting.is_some()
            || check.error.is_some()
            || check.verifying.is_some()
        {
            self.outgoing.push(Request::Discard(plan.id));
            return;
        }
        if plan.offset != 0
            || (!plan.metrics.is_empty() && plan.rows.len() != plan.metrics.len().min(PLAN_PAGE))
        {
            self.reject_plan(plan);
            return;
        }
        let draft = &check.draft;
        if matches!(
            draft.op,
            Operation::Rename
                | Operation::Mkdir
                | Operation::SaveShare
                | Operation::Copy
                | Operation::Move
        ) {
            let count = plan.metrics.len().max(plan.rows.len());
            let expected = if draft.op == Operation::Mkdir {
                1
            } else {
                draft.sources.len()
            };
            if count == 0 || count != expected || !matches_selection(draft, 0, &plan.rows) {
                self.reject_plan(plan);
                return;
            }
            if !check.review_only
                && applicable(&plan.rows)
                && plan
                    .metrics
                    .iter()
                    .all(|m| !m.conflict && m.decision == Decision::Apply)
            {
                self.continue_check(plan, PLAN_PAGE);
                return;
            }
        }
        let Some(Dialog::Checking(check)) = self.dialogs.pop() else {
            return;
        };
        let decisions = if plan.metrics.is_empty() {
            plan.rows.iter().map(|row| row.decision.clone()).collect()
        } else {
            plan.metrics.iter().map(|m| m.decision.clone()).collect()
        };
        // 取消同步预览时回到带有完整规则草稿的目录选择器。
        if !matches!(check.draft.op, Operation::Sync(_))
            && matches!(
                self.dialogs.last(),
                Some(Dialog::Picker(_) | Dialog::Input { .. })
            )
        {
            self.dialogs.pop();
        }
        self.dialogs.push(Dialog::Review {
            draft: check.draft,
            plan,
            conflict_task: check.conflict,
            decisions,
            summary: None,
            loading: None,
            cursor: Default::default(),
            button: 0,
        });
        self.message.clear();
    }

    fn continue_check(&mut self, plan: Plan, offset: usize) {
        let count = plan.metrics.len().max(plan.rows.len());
        if offset < count {
            if let Some(Dialog::Checking(check)) = self.dialogs.last_mut() {
                self.outgoing.push(Request::PreviewPage {
                    plan: plan.id.clone(),
                    offset,
                });
                check.verifying = Some((plan, offset));
            }
        } else {
            self.write(Write::Commit {
                plan: plan.id,
                decisions: vec![Decision::Apply; count],
            });
        }
    }

    pub(super) fn verify_page(&mut self, id: String, offset: usize, rows: Vec<PlanRow>) {
        let Some(Dialog::Checking(check)) = self.dialogs.last_mut() else {
            return;
        };
        let Some((plan, expected)) = &check.verifying else {
            return;
        };
        if plan.id != id || *expected != offset {
            return;
        }
        let valid = rows.len() == PLAN_PAGE.min(plan.metrics.len() - offset)
            && matches_selection(&check.draft, offset, &rows)
            && applicable(&rows);
        let (plan, _) = check.verifying.take().unwrap();
        if valid {
            self.continue_check(plan, offset + PLAN_PAGE);
        } else {
            self.reject_plan(plan);
        }
    }

    pub(super) fn write(&mut self, write: Write) {
        if !self.ready() || self.submitting.is_some() {
            self.message = "暂时无法提交".into();
            return;
        }
        let id = uuid::Uuid::new_v4().to_string();
        if let Some(dialog) = self.dialogs.last() {
            let close = match (&write, dialog) {
                (Write::EditRule { plan, .. }, Dialog::Advanced(_)) => {
                    1 + usize::from(plan.is_some())
                }
                (
                    Write::Control {
                        scope: crate::protocol::Scope::Rule(_),
                        action: Action::Delete,
                        ..
                    },
                    _,
                ) => 2,
                (
                    _,
                    Dialog::Text {
                        content: super::Content::Rule(_),
                        ..
                    },
                ) => 0,
                (_, Dialog::Background(_)) => 0,
                (_, Dialog::TaskMenu { .. }) => 2,
                (
                    Write::Control {
                        action: Action::Forget | Action::Release,
                        ..
                    },
                    _,
                ) => 2,
                (_, Dialog::Checking(check))
                    if check.draft.op == Operation::Mkdir
                        && self.share.as_ref().is_some_and(|p| p.browsing()) =>
                {
                    2
                }
                (_, Dialog::Checking(_) | Dialog::Review { .. }) => self.dialogs.len(),
                _ => 1,
            };
            let discard_on_failure = match (&write, dialog) {
                (Write::Commit { plan, .. }, Dialog::Checking(_)) => Some(plan.clone()),
                _ => None,
            };
            self.submitting = Some(Submission {
                id: id.clone(),
                close,
                discard_on_failure,
            });
            self.dialog_error = None;
        }
        self.message.clear();
        self.outgoing.push(Request::Write { id, write });
    }

    pub(super) fn receipt(&mut self, id: &str, accepted: bool, mut message: String) {
        if self
            .submitting
            .as_ref()
            .is_some_and(|pending| pending.id != id)
        {
            return;
        }
        if let Some(pending) = self.submitting.take() {
            if accepted {
                // 批次标识保留在任务记录中，主界面只反馈已提交的操作。
                if message.starts_with("已接收批次 ")
                    && let Some(text) = self.dialogs.last().and_then(submitted_notice)
                {
                    message = text;
                }
                if let Some(Dialog::Review {
                    draft:
                        Draft {
                            op: Operation::Sync(rule),
                            ..
                        },
                    conflict_task: None,
                    ..
                }) = self.dialogs.last()
                {
                    self.created_rule = Some(rule.name.clone());
                }
                self.dialogs
                    .truncate(self.dialogs.len().saturating_sub(pending.close));
            } else {
                if let Some(plan) = pending.discard_on_failure {
                    self.outgoing.push(Request::Discard(plan));
                    self.dialogs.pop();
                }
                if let Some(Dialog::Review { button, .. } | Dialog::Text { button, .. }) =
                    self.dialogs.last_mut()
                {
                    *button = 0;
                    self.dialog_error = Some(message.clone());
                } else if matches!(
                    self.dialogs.last(),
                    Some(Dialog::Background(_) | Dialog::Advanced(_) | Dialog::TaskMenu { .. })
                ) {
                    self.dialog_error = Some(message.clone());
                }
            }
        }
        if self.dialogs.is_empty()
            && let Some(panel) = self.share.as_mut().filter(|p| p.browsing())
        {
            if !message.is_empty() {
                panel.copy_notice = Some(super::Notice::new(
                    if accepted {
                        super::NoticeKind::Success
                    } else {
                        super::NoticeKind::Error
                    },
                    message,
                ));
            }
            return;
        }
        if accepted {
            if !message.is_empty() && !matches!(self.dialogs.last(), Some(Dialog::Background(_))) {
                if matches!(
                    self.dialogs.last(),
                    Some(Dialog::Text {
                        content: super::Content::Rule(_),
                        ..
                    })
                ) {
                    self.copy_notice(super::NoticeKind::Success, &message);
                } else {
                    self.notify(super::NoticeKind::Success, message);
                }
            }
        } else if self.dialogs.is_empty() {
            self.notify(super::NoticeKind::Error, message);
        } else {
            self.message = message;
        }
    }
}
