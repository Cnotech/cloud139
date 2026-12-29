use super::{App, Choice, Dialog, Item, Status};
use crate::protocol::{Action, Operation, Rule, Scope, Task, Write};

use crossterm::event::KeyCode::{self, Char, Delete, Esc};

pub(in crate::tui) enum Content {
    Version(crate::tui::version::Update),
    File { item: Item, trash: bool },
    Task(Box<Task>),
    Rule(Box<Rule>),
    Log(Box<Rule>),
    Help(Vec<(&'static str, &'static str)>),
    Exit(super::ExitPrompt),
    Message(Vec<String>),
}

impl From<Vec<String>> for Content {
    fn from(lines: Vec<String>) -> Self {
        Self::Message(lines)
    }
}

impl Choice {
    // 绑定随操作走，文案、任务状态和按钮顺序变化时仍与实际动作一致。
    pub(in crate::tui) fn shortcut(&self) -> (KeyCode, &'static str) {
        const CONFIRM: (KeyCode, &str) = (Char('y'), "y");
        match self {
            Self::RuleRecord => (Char('i'), "i"),
            Self::EditRule => (Char('e'), "e"),
            Self::Close => (Esc, "Esc"),
            Self::ExitClient => (Char('c'), "c"),
            Self::AskShutdown => (Char('s'), "s"),
            Self::Shutdown => CONFIRM,
            Self::Write(Write::Control { action, .. }) => match action {
                Action::Pause | Action::Resume => (Char('p'), "p"),
                Action::Retry | Action::Recheck => (Char('r'), "r"),
                Action::Up => (Char('u'), "u"),
                Action::Down => (Char('d'), "d"),
                Action::RunNow => (Char('g'), "g"),
                Action::Cancel
                | Action::Delete
                | Action::Clear
                | Action::Forget
                | Action::Release => CONFIRM,
            },
            Self::Write(_) => CONFIRM,
            Self::Operation(op, _) => match op {
                Operation::Download => (Char('d'), "d"),
                Operation::Restore => (Char('r'), "r"),
                Operation::Purge | Operation::Remove => (Delete, "Del"),
                Operation::Upload => (Char('u'), "u"),
                Operation::Mkdir => (Char('n'), "n"),
                Operation::Rename => (KeyCode::F(2), "F2"),
                Operation::Copy => (Char('c'), "c"),
                Operation::Move => (Char('m'), "m"),
                Operation::Sync(_) => (Char('s'), "s"),
            },
            Self::NewRule(true) => (Char('u'), "u"),
            Self::NewRule(false) => (Char('d'), "d"),
            Self::FailedParent(_) => (Char('d'), "d"),
            Self::RuleTasks(_, true) => (Char('e'), "e"),
            Self::RuleTasks(_, false) => (Char('b'), "b"),
            Self::TaskMore(_) => (KeyCode::F(10), "F10"),
            Self::TaskTarget(_) => (Char('t'), "t"),
            Self::LocateRule(_) => (Char('s'), "s"),
            Self::RuleDelete(_) | Self::TaskCancel(_) | Self::ClearTask { .. } => (Delete, "Del"),
            Self::TaskForget(_) | Self::Release(_) => (Char('x'), "x"),
            Self::CopyPath(_) | Self::ReviewConflict(_) => (Char('c'), "c"),
        }
    }
}

fn log_task_detail(task: &Task) {
    // 只写入结构化诊断字段，不记录路径、文件名或服务端返回的说明。
    fn id(value: &str) -> &str {
        if uuid::Uuid::try_parse(value).is_ok() {
            value
        } else {
            "-"
        }
    }
    fn digest(value: Option<&str>) -> &str {
        value
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .unwrap_or("-")
    }
    let evidence = &task.evidence;
    log::debug!(target: "cloud139::debug",
        "传输任务详情 event=task_detail task_id={} job_id={} status={:?} created={} attempt={} receipts={} modified={} size={} source_sha256={} target_sha256={}",
        id(&task.id), id(&task.job), task.status, evidence.created, evidence.attempt, evidence.receipts,
        evidence.modified.map_or_else(|| "-".into(), |v| v.to_string()),
        task.total.map_or_else(|| "-".into(), |v| v.to_string()),
        digest(evidence.hash.as_deref()), digest(evidence.existing_hash.as_deref())
    );
}

fn task_buttons(task: &Task) -> Vec<(&'static str, Choice)> {
    let scope = Scope::Task(task.id.clone());
    let control = |action| {
        Choice::Write(Write::Control {
            scope: scope.clone(),
            action,
            revision: task.revision,
        })
    };
    let mut buttons = vec![("关闭", Choice::Close)];
    let mut secondary = Vec::new();
    if task.status == Status::Waiting {
        secondary.extend([
            ("提前", control(Action::Up)),
            ("延后", control(Action::Down)),
        ]);
    }
    if let Some(rule) = &task.rule {
        secondary.push(("同步规则", Choice::LocateRule(rule.clone())));
    }
    if secondary.len() > 1 {
        buttons.push(("更多", Choice::TaskMore(secondary)));
    } else {
        buttons.extend(secondary);
    }
    if let Some(parent) = &task.evidence.failed_parent {
        buttons.push(("查看失败目录", Choice::FailedParent(parent.clone())));
    }
    match task.status {
        Status::Done => {
            buttons.push((
                "移除记录",
                Choice::ClearTask {
                    id: task.id.clone(),
                    name: task.name.clone(),
                    revision: task.revision,
                },
            ));
        }
        Status::Waiting | Status::Running => buttons.extend([
            ("暂停", control(Action::Pause)),
            ("取消任务", Choice::TaskCancel(task.clone())),
        ]),
        Status::Paused => buttons.extend([
            ("继续", control(Action::Resume)),
            ("取消任务", Choice::TaskCancel(task.clone())),
        ]),
        Status::Skipped if super::sync_conflict(task) => {
            buttons.push(("处理冲突", Choice::ReviewConflict(task.clone())));
        }
        Status::Failed => buttons.push(("重试", control(Action::Retry))),
        Status::Unknown => {
            buttons.extend([
                ("查看目标", Choice::TaskTarget(task.clone())),
                ("重新查询", control(Action::Recheck)),
                if task.evidence.hidden {
                    ("解除占用", Choice::Release(task.clone()))
                } else {
                    ("结束跟踪", Choice::TaskForget(task.clone()))
                },
            ]);
        }
        _ => {}
    }
    buttons
}

impl App {
    // 状态变化时只替换同一任务的详情，避免把原先的暂停焦点留在移除按钮上。
    pub(super) fn refresh_task_detail(&mut self) {
        let mut changed = false;
        for dialog in &mut self.dialogs {
            if let Dialog::Text {
                content: Content::Task(previous),
                buttons,
                button,
                ..
            } = dialog
                && let Some(task) = self.tasks.iter().find(|t| {
                    t.id == previous.id
                        && (t.status != previous.status || t.revision != previous.revision)
                })
            {
                log_task_detail(task);
                *buttons = task_buttons(task);
                *button = 0;
                **previous = task.clone();
                changed = true;
            }
        }
        if changed
            && matches!(self.dialogs.last(), Some(Dialog::TaskMenu { .. }))
            && self.submitting.is_none()
        {
            self.close_dialog();
        }
    }

    pub(super) fn file_info(&mut self, item: Item, trash: bool) {
        let mut actions = vec![("关闭", Choice::Close)];
        if trash {
            actions.push((
                "还原",
                Choice::Operation(Operation::Restore, vec![item.clone()]),
            ));
            actions.push((
                "永久删除",
                Choice::Operation(Operation::Purge, vec![item.clone()]),
            ));
        } else if !item.id.is_empty() {
            actions.push((
                "下载",
                Choice::Operation(Operation::Download, vec![item.clone()]),
            ));
        }
        self.dialog(
            if trash {
                "回收站详情"
            } else {
                "文件详情"
            },
            Content::File { item, trash },
            actions,
            false,
        );
    }

    pub(super) fn confirm_control(
        &mut self,
        title: &str,
        message: String,
        scope: Scope,
        action: Action,
        revision: u64,
    ) {
        let confirm = match action {
            Action::Clear => "清除",
            Action::Cancel => "确认取消",
            Action::Delete => "确认删除",
            Action::Forget => "确认结束",
            Action::Release => "确认解除",
            _ => "确认",
        };
        self.dialog(
            title,
            vec![message],
            vec![
                ("取消", Choice::Close),
                (
                    confirm,
                    Choice::Write(Write::Control {
                        scope,
                        action,
                        revision,
                    }),
                ),
            ],
            true,
        );
    }

    pub(super) fn task_info(&mut self, task: Task) {
        log_task_detail(&task);
        let buttons = task_buttons(&task);
        self.dialog("任务详情", Content::Task(Box::new(task)), buttons, false);
    }

    fn rule_buttons(rule: &Rule, log: bool) -> Vec<(&'static str, Choice)> {
        if log {
            let mut buttons = vec![
                ("上一步", Choice::Close),
                ("查看传输任务", Choice::RuleTasks(rule.id.clone(), false)),
            ];
            if rule.issues > 0 {
                buttons.push(("处理异常", Choice::RuleTasks(rule.id.clone(), true)));
            }
            return buttons;
        }
        let control = |action| {
            Choice::Write(Write::Control {
                scope: Scope::Rule(rule.id.clone()),
                action,
                revision: rule.revision,
            })
        };
        let mut buttons = vec![("关闭", Choice::Close)];
        if !rule.paused {
            buttons.push(("立即同步", control(Action::RunNow)));
        }
        buttons.push(("日志", Choice::RuleRecord));
        buttons.push(("编辑", Choice::EditRule));
        buttons.push(if rule.paused {
            ("恢复", control(Action::Resume))
        } else {
            ("暂停", control(Action::Pause))
        });
        buttons.push(("删除", Choice::RuleDelete(rule.clone())));
        buttons
    }

    pub(super) fn rule_info(&mut self, rule: Rule) {
        let buttons = Self::rule_buttons(&rule, false);
        self.dialog(
            "同步规则详情",
            Content::Rule(Box::new(rule)),
            buttons,
            false,
        );
    }
    pub(super) fn rule_record(&mut self) {
        if let Some(Dialog::Text {
            content: Content::Rule(rule),
            ..
        }) = self.dialogs.last()
        {
            self.dialog(
                "同步日志",
                Content::Log(rule.clone()),
                Self::rule_buttons(rule, true),
                false,
            );
        }
    }
    pub(super) fn refresh_rules(&mut self) {
        for dialog in &mut self.dialogs {
            let Dialog::Text {
                content,
                buttons,
                button,
                ..
            } = dialog
            else {
                continue;
            };
            let log = matches!(content, Content::Log(_));
            let (Content::Rule(rule) | Content::Log(rule)) = content else {
                continue;
            };
            if let Some(new) = self.rules.iter().find(|r| r.id == rule.id) {
                if rule.paused != new.paused || (rule.issues == 0) != (new.issues == 0) {
                    *button = 0;
                }
                **rule = new.clone();
                *buttons = Self::rule_buttons(new, log);
            } else {
                *buttons = vec![("关闭", Choice::Close)];
                *content = Content::Message(vec!["规则已删除".into()]);
                *button = 0;
            }
        }
    }
}
