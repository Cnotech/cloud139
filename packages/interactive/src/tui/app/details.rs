use super::{App, Choice, Dialog, Item, Status};
use crate::protocol::{Action, Operation, Rule, Scope, Task, Write};

use crossterm::event::KeyCode::{self, Char, Delete, Esc};

pub(in crate::tui) enum Content {
    File { item: Item, trash: bool },
    Task(Box<Task>),
    Rule(Box<Rule>),
    Help(Vec<(&'static str, &'static str)>),
    Message(Vec<String>),
}

impl Content {
    pub(in crate::tui) fn has_record(&self) -> bool {
        matches!(self, Self::Task(_) | Self::Rule(_))
    }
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
            Self::Record => (Char('i'), "i"),
            Self::Close => (Esc, "Esc"),
            Self::ExitClient => (Char('c'), "c"),
            Self::AskShutdown => (Char('s'), "s"),
            Self::Shutdown => CONFIRM,
            Self::Write(Write::Control { action, scope, .. }) => match action {
                Action::Resume if matches!(scope, Scope::Job(_)) => (Char('s'), "s"),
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
            Self::Job(_) | Self::RuleTasks(_) => (Char('b'), "b"),
            Self::JobTasks(_) | Self::TaskTarget(_) => (Char('t'), "t"),
            Self::LocateRule(_) => (Char('s'), "s"),
            Self::RuleDelete(_)
            | Self::TaskCancel(_)
            | Self::ClearTask { .. }
            | Self::JobCancel(_) => (Delete, "Del"),
            Self::TaskForget(_) | Self::Release(_) => (Char('x'), "x"),
            Self::CopyPath(_) | Self::ReviewConflict(_) => (Char('c'), "c"),
        }
    }
}

fn job_button(task: &Task) -> Option<(&'static str, Choice)> {
    task.has_job_peers
        .then(|| ("管理同批任务", Choice::Job(task.job.clone())))
}

fn task_record(task: &Task) -> Vec<String> {
    let mut lines = vec![
        format!(
            "{}  {}",
            super::super::screen::status(task.status),
            task.name
        ),
        format!("来源：{}", cloud139::display_path(&task.source)),
        format!(
            "目标：{}",
            if task.target.is_empty() {
                "实际落点尚未确认"
            } else {
                cloud139::display_path(&task.target)
            }
        ),
        format!("任务：{}  批次：{}", task.id, task.job),
        task.detail.clone(),
    ];
    if task.status == Status::Unknown {
        lines.push("该条目的结果尚未确认。".into());
    }
    let evidence = &task.evidence;
    let time = super::super::screen::datetime;
    lines.push(format!(
        "提交 {} · 尝试 {} 次 · 有回执步骤 {} 个",
        time(Some(evidence.created)),
        evidence.attempt,
        evidence.receipts
    ));
    lines.push(format!(
        "来源修改 {} · 大小 {}",
        time(evidence.modified),
        task.total
            .map(|n| format!("{n} B"))
            .unwrap_or_else(|| "未知".into())
    ));
    if let Some(hash) = &evidence.hash {
        lines.push(format!("源 SHA-256 {hash}"));
    }
    if let Some(hash) = &evidence.existing_hash {
        lines.push(format!("原目标 SHA-256 {hash}"));
    }
    lines
}

fn completed_dialog(task: Task) -> Dialog {
    let remove = Choice::ClearTask {
        id: task.id.clone(),
        name: task.name.clone(),
        revision: task.revision,
    };
    Dialog::Text {
        notice: None,
        title: "任务详情".into(),
        content: Content::Task(Box::new(task)),
        scroll: 0,
        buttons: vec![
            ("关闭", Choice::Close),
            ("记录", Choice::Record),
            ("移除任务", remove),
        ],
        button: 0,
        danger: false,
    }
}

impl App {
    // 传输完成时只替换同一任务的详情，避免把原先的暂停焦点留在移除按钮上。
    pub(super) fn refresh_completed_detail(&mut self) {
        for dialog in &mut self.dialogs {
            if let Dialog::Text {
                content: Content::Task(previous),
                ..
            } = dialog
                && previous.status != Status::Done
                && let Some(task) = self
                    .tasks
                    .iter()
                    .find(|t| t.id == previous.id && t.status == Status::Done)
            {
                *dialog = completed_dialog(task.clone());
            }
        }
    }

    pub(super) fn open_record(&mut self) {
        let task = match self.dialogs.last() {
            Some(Dialog::Text {
                content: Content::Rule(rule),
                ..
            }) => return self.rule_record(*rule.clone()),
            Some(Dialog::Text {
                content: Content::Task(task),
                ..
            }) => task,
            _ => return,
        };
        let mut buttons = vec![("关闭", Choice::Close)];
        buttons.extend(job_button(task));
        if task.status == Status::Done && !task.target.is_empty() {
            buttons.push(("复制路径", Choice::CopyPath(task.target.clone())));
        }
        if let Some(rule) = &task.rule {
            buttons.push(("同步规则", Choice::LocateRule(rule.clone())));
        }
        self.dialog("记录", task_record(task), buttons, false);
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
        if task.status == Status::Done {
            self.dialogs.push(completed_dialog(task));
            return;
        }
        let scope = Scope::Task(task.id.clone());
        let control = |action| {
            Choice::Write(Write::Control {
                scope: scope.clone(),
                action,
                revision: task.revision,
            })
        };
        let mut buttons = vec![("关闭", Choice::Close), ("记录", Choice::Record)];
        if !matches!(task.status, Status::Running | Status::Paused) {
            buttons.extend(job_button(&task));
        }
        match task.status {
            Status::Waiting => buttons.extend([
                ("暂停", control(Action::Pause)),
                ("提前", control(Action::Up)),
                ("延后", control(Action::Down)),
                ("取消任务", Choice::TaskCancel(task.clone())),
            ]),
            Status::Running => buttons.extend([
                ("暂停任务", control(Action::Pause)),
                ("取消任务", Choice::TaskCancel(task.clone())),
            ]),
            Status::Paused => buttons.extend([
                ("继续任务", control(Action::Resume)),
                ("取消任务", Choice::TaskCancel(task.clone())),
            ]),
            Status::Skipped if super::sync_conflict(&task) => {
                buttons.push(("处理同步冲突", Choice::ReviewConflict(task.clone())));
            }
            Status::Failed => buttons.push(("重试失败项", control(Action::Retry))),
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

        self.dialog("任务详情", Content::Task(Box::new(task)), buttons, false);
    }

    pub(super) fn rule_info(&mut self, rule: Rule) {
        let (label, action) = if rule.paused {
            ("启用规则", Action::Resume)
        } else {
            ("暂停规则", Action::Pause)
        };
        let toggle = Choice::Write(Write::Control {
            scope: Scope::Rule(rule.id.clone()),
            action,
            revision: rule.revision,
        });
        self.dialog(
            "同步规则",
            Content::Rule(Box::new(rule)),
            vec![
                ("关闭", Choice::Close),
                ("记录", Choice::Record),
                (label, toggle),
            ],
            false,
        );
    }

    fn rule_record(&mut self, rule: Rule) {
        let scope = Scope::Rule(rule.id.clone());
        let control = |action| {
            Choice::Write(Write::Control {
                scope: scope.clone(),
                action,
                revision: rule.revision,
            })
        };
        let direction = if rule.spec.upload {
            "服务主机 → 云端"
        } else {
            "云端 → 服务主机"
        };
        let phase = if rule.paused {
            "已暂停"
        } else {
            "已启用"
        };
        let lines = vec![
            format!(
                "{phase}  {direction}  每 {} 分钟",
                rule.spec.interval_minutes
            ),
            format!("服务主机：{}", cloud139::display_path(&rule.spec.local)),
            format!("云端：cloud:{}", rule.spec.cloud),
            format!(
                "排除项：{}",
                if rule.spec.excludes.is_empty() {
                    "无".into()
                } else {
                    rule.spec.excludes.join("、")
                }
            ),
            rule.detail.clone(),
            format!(
                "最近尝试 {} · 成功 {}",
                super::super::screen::datetime(rule.last_attempt),
                super::super::screen::datetime(rule.last_success)
            ),
            format!(
                "下次执行 {} · 未解决 {} 项",
                if rule.paused {
                    "已暂停".into()
                } else {
                    super::super::screen::datetime(Some(rule.next_run))
                },
                rule.issues
            ),
        ];
        let mut buttons = vec![
            ("关闭", Choice::Close),
            ("传输批次", Choice::RuleTasks(rule.id.clone())),
        ];
        if !rule.paused {
            buttons.push(("立即运行", control(Action::RunNow)));
        }
        buttons.push(("删除规则", Choice::RuleDelete(rule)));
        self.dialog("记录", lines, buttons, false);
    }

    pub(super) fn job_info(&mut self, job: String) {
        let scopes = Scope::Job(job.clone());
        let control = |action| {
            Choice::Write(Write::Control {
                scope: scopes.clone(),
                action,
                revision: self.revision,
            })
        };
        let members = self.tasks.iter().filter(|task| task.job == job);
        let waiting = members.clone().any(|task| task.status == Status::Waiting);
        let count = members.count();
        let mut buttons = vec![
            ("关闭", Choice::Close),
            ("查看子项", Choice::JobTasks(job.clone())),
            ("暂停", control(Action::Pause)),
            ("恢复批次", control(Action::Resume)),
            ("重试失败项", control(Action::Retry)),
        ];
        if waiting {
            buttons.extend([
                ("提前批次", control(Action::Up)),
                ("延后批次", control(Action::Down)),
            ]);
        }
        buttons.push(("取消批次", Choice::JobCancel(job.clone())));
        self.dialog(
            "传输批次",
            vec![format!("{job}  ·  本页 {count} 个子项")],
            buttons,
            false,
        );
    }
}
