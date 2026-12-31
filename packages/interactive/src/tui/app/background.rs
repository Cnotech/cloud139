use super::{App, Cursor, Dialog, Notice, NoticeKind};
use crate::protocol::{Background, Operation, Request, TASK_PAGE, Write};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use std::time::Instant;

#[derive(Default)]
pub(in crate::tui) struct Activity {
    pub cursor: Cursor,
    pub detail: Option<String>,
    pub scroll: usize,
    pub offset: usize,
    pub max_scroll: usize,
    pub button: Option<usize>,
}

pub(in crate::tui) struct Feedback {
    pub notice: Notice,
    count: usize,
    problems: usize,
}

impl Background {
    pub(in crate::tui) fn name(&self) -> &'static str {
        match self.op {
            Operation::Mkdir => "新建文件夹",
            Operation::Rename => "重命名",
            Operation::SaveShare => "转存",
            Operation::Copy => "复制",
            Operation::Move => "移动",
            Operation::Remove => "移入回收站",
            Operation::Restore => "还原",
            Operation::Purge => "永久删除",
            _ => "后台操作",
        }
    }

    pub(in crate::tui) fn status(&self) -> &'static str {
        if self.checking > 0 {
            "核查中"
        } else if self.running > 0 {
            "进行中"
        } else if self.pending > 0 {
            "等待中"
        } else if self.unknown > 0 {
            "结果未确认"
        } else if self.failed() > 0 {
            if self.done == 0 {
                "失败"
            } else {
                "部分失败"
            }
        } else if self.skipped == self.total {
            "已跳过"
        } else {
            "已完成"
        }
    }

    pub(in crate::tui) fn summary(&self) -> String {
        [
            (self.done, "成功"),
            (self.failed(), "失败"),
            (self.unknown, "结果未确认"),
            (self.skipped, "跳过"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(count, label)| format!("{label} {count} 项"))
        .collect::<Vec<_>>()
        .join("，")
    }
}

impl Activity {
    pub(in crate::tui) fn actions(
        &self,
        records: &[Background],
    ) -> Vec<(KeyCode, &'static str, &'static str)> {
        use KeyCode::*;
        if let Some(job) = &self.detail {
            let mut actions = vec![(Esc, "Esc", "上一步")];
            if let Some(record) = records.iter().find(|r| &r.job == job)
                && record.pending == 0
                && record.unknown > 0
            {
                actions.push((Char('r'), "r", "重新查询"));
            }
            return actions;
        }
        let mut actions = vec![(Esc, "Esc", "关闭")];
        if let Some(current) = records.get(self.cursor.index) {
            actions.push((Enter, "Enter", "详情"));
            if current.removable() {
                actions.push((Delete, "Del", "移除记录"));
            }
        }
        if records.iter().any(Background::removable) {
            actions.push((Char('c'), "c", "清除已结束"));
        }
        actions
    }
}

impl App {
    pub(in crate::tui) fn background_progress(&self) -> Option<String> {
        let mut pending = self.totals.background.iter().filter(|r| r.pending > 0);
        let current = pending.next()?;
        let label = if current.checking > 0 {
            format!("正在核查{}结果", current.name())
        } else if current.running == 0 {
            format!("等待{}", current.name())
        } else {
            format!("正在{}", current.name())
        };
        let mut text = format!(
            "{label}…  {} / {} 项",
            current.total - current.pending,
            current.total
        );
        let others = pending.count();
        if others > 0 {
            text.push_str(&format!("  ·  另有 {others} 个后台操作"));
        }
        Some(text)
    }

    pub(super) fn accept_background(&mut self, record: Background) {
        let old = self
            .totals
            .background
            .iter()
            .position(|r| r.job == record.job);
        if record.pending == 0 && old.is_none_or(|i| self.totals.background[i].pending > 0) {
            self.background_finished(&record);
        }
        if let Some(index) = old {
            self.totals.background[index] = record;
        } else {
            self.totals.background.push(record);
        }
    }

    pub(super) fn update_background(&mut self, records: &[Background]) {
        // 用批次标识恢复焦点，不能因前一条到期而误移除下一条。
        let previous = self
            .totals
            .background
            .iter()
            .map(|r| (r.job.as_str(), r.pending))
            .collect::<std::collections::HashMap<_, _>>();
        let finished: Vec<_> = records
            .iter()
            .filter(|r| r.pending == 0 && previous.get(r.job.as_str()).is_some_and(|n| *n > 0))
            .collect();
        for dialog in &mut self.dialogs {
            if let Dialog::Background(view) = dialog {
                if let Some(index) = self
                    .totals
                    .background
                    .get(view.cursor.index)
                    .and_then(|old| records.iter().position(|r| r.job == old.job))
                {
                    view.cursor.index = index;
                }
                view.cursor.shift(0, records.len());
                if view.actions(records) != view.actions(&self.totals.background) {
                    view.button = None;
                }
            }
        }
        for record in finished {
            self.background_finished(record);
        }
    }

    fn background_finished(&mut self, record: &Background) {
        if let Some(panel) = self.share.as_mut()
            && panel.saving.remove(&record.job)
            && panel.browsing()
            && panel.pending.is_none()
            && panel.status.is_empty()
            && self.dialogs.is_empty()
        {
            let (kind, text) = if record.failed() + record.unknown > 0 {
                (
                    NoticeKind::Warning,
                    format!("转存结束，{}，请查看后台操作", record.summary()),
                )
            } else {
                (NoticeKind::Success, format!("已转存 {} 项", record.done))
            };
            panel.copy_notice = Some(Notice::new(kind, text));
            return;
        }
        if let Some(Dialog::Picker(picker)) = self.dialogs.last_mut()
            && picker.creating.as_ref() == Some(&record.job)
        {
            picker.creating = None;
            if record.done == 1 {
                let path = picker.listing.path.clone();
                self.picker_navigate(crate::protocol::View::Directory(path));
            } else {
                self.message = "新建未成功，请查看后台操作记录".into();
            }
            return;
        }
        let old = self
            .background_notice
            .as_ref()
            .filter(|f| f.notice.expires > Instant::now());
        let count = old.map_or(1, |f| f.count + 1);
        let problems =
            old.map_or(0, |f| f.problems) + usize::from(record.failed() + record.unknown > 0);
        let text = match (count, problems) {
            (1, 0) if record.skipped > 0 => format!("{}结束，{}", record.name(), record.summary()),
            (1, 0) => format!("已{} {} 项", record.name(), record.done),
            (1, _) => format!("{}结束，{}", record.name(), record.summary()),
            (_, 0) => format!("已完成 {count} 个后台操作"),
            _ => format!("{count} 个后台操作已结束，{problems} 个需核对"),
        };
        let kind = if problems == 0 {
            NoticeKind::Success
        } else {
            NoticeKind::Warning
        };
        self.background_notice = Some(Feedback {
            count,
            problems,
            notice: Notice::new(kind, text),
        });
    }

    pub(super) fn background_key(&mut self, key: KeyEvent) {
        use KeyCode::*;
        let Some(Dialog::Background(view)) = self.dialogs.last_mut() else {
            return;
        };
        let records = &self.totals.background;
        let actions = view.actions(records);
        if super::input::move_focus(&mut view.button, actions.len(), key) {
            return;
        }
        let delta = super::input::movement(key.code).unwrap_or(0);
        if delta != 0 {
            if view.detail.is_some() {
                view.scroll = view
                    .scroll
                    .saturating_add_signed(delta)
                    .min(view.max_scroll);
                if delta > 0
                    && view.scroll + 4 >= view.max_scroll
                    && let Some(record) = records
                        .iter()
                        .find(|r| Some(&r.job) == view.detail.as_ref())
                    && record.offset == Some(view.offset)
                    && view.offset + TASK_PAGE < record.total
                {
                    view.offset += TASK_PAGE;
                    self.outgoing.push(Request::BackgroundPage(Some((
                        record.job.clone(),
                        view.offset,
                    ))));
                }
            } else {
                view.cursor.shift(delta, records.len());
            }
            return;
        }
        if key.kind != KeyEventKind::Press || !key.modifiers.is_empty() {
            return;
        }
        let code = if key.code == Enter
            && let Some(index) = view.button
        {
            actions.get(index).map_or(Esc, |a| a.0)
        } else {
            key.code
        };
        if !actions.iter().any(|a| a.0 == code) {
            return;
        }
        match code {
            Esc => self.close_dialog(),
            Enter => {
                self.dialog_error = None;
                let job = records[view.cursor.index].job.clone();
                self.outgoing
                    .push(Request::BackgroundPage(Some((job.clone(), 0))));
                self.dialogs.push(Dialog::Background(Activity {
                    detail: Some(job),
                    ..Default::default()
                }));
            }
            Delete | Char('c') => {
                let jobs = if code == Delete {
                    vec![records[view.cursor.index].job.clone()]
                } else {
                    records
                        .iter()
                        .filter(|r| r.removable())
                        .map(|r| r.job.clone())
                        .collect()
                };
                self.background_notice = None;
                self.write(Write::ClearBackground { jobs });
            }
            Char('r') => {
                let job = view.detail.clone().unwrap();
                self.background_notice = None;
                self.write(Write::RecheckBackground { job });
            }
            _ => {}
        }
    }
}
