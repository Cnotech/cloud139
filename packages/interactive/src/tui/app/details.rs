use super::{App, Choice, Item, Status};
use crate::protocol::{Action, Operation, Rule, Scope, Task, Write};

impl App {
    pub(super) fn file_menu(&mut self, items: Vec<Item>) {
        if items.is_empty() {
            return;
        }
        let caption = if items.len() == 1 {
            items[0].path.clone()
        } else {
            format!("已选 {} 项", items.len())
        };
        let mut actions = vec![
            ("关闭", Choice::Close),
            (
                "下载",
                Choice::Operation(Operation::Download, items.clone()),
            ),
            ("复制", Choice::Operation(Operation::Copy, items.clone())),
            ("移动", Choice::Operation(Operation::Move, items.clone())),
        ];
        if items.len() == 1 {
            actions.push(("改名", Choice::Operation(Operation::Rename, items.clone())));
        }
        actions.push(("回收", Choice::Operation(Operation::Remove, items)));
        self.dialog("文件操作", vec![caption], actions, false);
    }

    pub(super) fn file_info(&mut self, item: Item, trash: bool) {
        let mut lines = vec![
            item.path.clone(),
            format!(
                "大小：{}  修改时间 (UTC+8)：{}",
                super::super::screen::size(&item),
                super::super::screen::datetime(item.modified)
            ),
        ];
        let mut actions = vec![("关闭", Choice::Close)];
        if trash {
            lines.push(format!(
                "剩余保留期：{}",
                item.remaining_days
                    .map(|days| format!("{days} 天"))
                    .unwrap_or_else(|| "未知".into())
            ));
            if item.dir {
                lines.push("此目录的操作包含其子项。".into());
            }
            actions.push((
                "还原",
                Choice::Operation(Operation::Restore, vec![item.clone()]),
            ));
            actions.push(("永久删除", Choice::Operation(Operation::Purge, vec![item])));
        } else if item.id.is_empty() {
            lines.push("云端未提供唯一标识，此条目无法提交操作。".into());
        } else {
            actions.push(("下载", Choice::Operation(Operation::Download, vec![item])));
        }
        self.dialog("条目详情", lines, actions, false);
    }

    pub(super) fn confirm_control(
        &mut self,
        title: &str,
        message: String,
        scope: Scope,
        action: Action,
        revision: u64,
    ) {
        self.dialog(
            title,
            vec![message],
            vec![
                ("取消", Choice::Close),
                (
                    "确认",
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
        let scope = Scope::Task(task.id.clone());
        let control = |action| {
            Choice::Write(Write::Control {
                scope: scope.clone(),
                action,
                revision: task.revision,
            })
        };
        let mut buttons = vec![
            ("关闭", Choice::Close),
            ("批次", Choice::Job(task.job.clone())),
        ];
        let mut lines = vec![
            format!(
                "{}  {}",
                super::super::screen::status(task.status),
                task.name
            ),
            format!("来源：{}", task.source),
            format!(
                "目标：{}",
                if task.target.is_empty() {
                    "实际落点尚未确认"
                } else {
                    &task.target
                }
            ),
            format!("任务：{}  批次：{}", task.id, task.job),
            task.detail.clone(),
        ];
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
        match task.status {
            Status::Waiting => buttons.extend([
                ("暂停", control(Action::Pause)),
                ("提前", control(Action::Up)),
                ("延后", control(Action::Down)),
                ("取消任务", Choice::TaskCancel(task.clone())),
            ]),
            Status::Running => buttons.extend([
                ("暂停", control(Action::Pause)),
                ("取消任务", Choice::TaskCancel(task.clone())),
            ]),
            Status::Paused => buttons.extend([
                ("继续", control(Action::Resume)),
                ("取消任务", Choice::TaskCancel(task.clone())),
            ]),
            Status::Skipped if super::sync_conflict(&task) => {
                buttons.push(("处理同步冲突", Choice::ReviewConflict(task.clone())));
            }
            Status::Failed => buttons.push(("重试失败项", control(Action::Retry))),
            Status::Unknown => {
                lines.push("该条目的结果尚未确认。".into());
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
        if task.status == Status::Done && !task.target.is_empty() {
            buttons.push(("复制路径", Choice::CopyPath(task.target.clone())));
        }
        if let Some(rule) = &task.rule {
            buttons.push(("同步规则", Choice::LocateRule(rule.clone())));
        }
        self.dialog("任务详情", lines, buttons, false);
    }

    pub(super) fn rule_info(&mut self, rule: Rule) {
        let scope = Scope::Rule(rule.id.clone());
        let control = |action| {
            Choice::Write(Write::Control {
                scope: scope.clone(),
                action,
                revision: rule.revision,
            })
        };
        let direction = if rule.spec.upload {
            "本机 → 云端"
        } else {
            "云端 → 本机"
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
            format!("服务主机：{}", rule.spec.local),
            format!("云端：{}", rule.spec.cloud),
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
        if rule.paused {
            buttons.push(("启用", control(Action::Resume)));
        } else {
            buttons.extend([
                ("暂停", control(Action::Pause)),
                ("立即运行", control(Action::RunNow)),
            ]);
        }
        buttons.push(("删除规则", Choice::RuleDelete(rule)));
        self.dialog("同步规则", lines, buttons, false);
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
            ("继续", control(Action::Resume)),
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
