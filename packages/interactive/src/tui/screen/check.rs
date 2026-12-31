use super::{FG, GOLD, GRAY, Hit, RED, STRONG, Screen, actions::Action};
use crate::{protocol::Operation, tui::app::Check};
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

pub(super) fn bounds(check: &Check, row_gap: u16) -> (u16, u16, &'static str) {
    if check.conflict.is_some() {
        return super::conflict::bounds(row_gap);
    }
    match check.draft.op {
        Operation::Mkdir => (62, 14, "新建文件夹"),
        Operation::Rename => (62, 14, "重命名"),
        Operation::SaveShare => (74, 18, "转存到我的云盘"),
        Operation::Copy => (74, 18, "复制到"),
        Operation::Move => (74, 18, "移动到"),
        Operation::Upload => (74, 18, "确认上传"),
        Operation::Download => (
            74,
            super::review::download_height(check.draft.sources.len(), row_gap),
            "下载",
        ),
        Operation::Remove | Operation::Purge | Operation::Restore => {
            super::review::trash_bounds(&check.draft)
        }
        Operation::Sync(_) => (76, 22, "新建同步规则"),
    }
}

impl Screen<'_, '_> {
    pub(super) fn checking(&mut self, area: Rect, check: &Check, escape: &str) {
        let draft = &check.draft;
        let mut actions = vec![Action::new("Esc", escape, Hit::Key(KeyCode::Esc))];
        if matches!(draft.op, Operation::Sync(_)) {
            actions.push(Action::new("a", "高级", Hit::Key(KeyCode::Char('a'))));
        }
        if check.error.is_some() {
            if draft.share_download() {
                actions.push(Action::new("F8", "更换目录", Hit::Key(KeyCode::F(8))));
            }
            actions.push(Action::new("F9", "重试", Hit::Key(KeyCode::F(9))));
        }
        let feedback = self.actions(area, &actions, None);
        let stride = 1 + self.row_gap;
        let line = |y| Rect::new(area.x, y, area.width, 1);
        let mut y = area.y;
        if let Operation::Sync(rule) = &draft.op {
            self.text(line(y), &rule.name, STRONG);
            let (from, to) = super::rule_paths(rule);
            self.tail_text(line(y + 2), &format!("来源  {from}"), FG);
            self.tail_text(line(y + 3), &format!("目标  {to}"), FG);
        } else if matches!(draft.op, Operation::Upload | Operation::Download)
            && check.conflict.is_none()
        {
            let base = self.transfer_heading(area, draft);
            let download = draft.op == Operation::Download;
            let scope = if download && draft.sources.iter().any(|item| item.dir) {
                "，包含目录及子项"
            } else {
                ""
            };
            let summary_y = y + 2 + u16::from(download);
            self.text(
                line(summary_y),
                &format!("已选 {} 项{scope}", draft.sources.len()),
                GRAY,
            );
            self.divider(area, summary_y + 1);
            let inset = if download { 2 } else { 0 };
            let capacity = (feedback.y - (y + 5)).div_ceil(stride);
            for (i, item) in draft.sources.iter().take(capacity.into()).enumerate() {
                self.path(
                    Rect::new(
                        area.x + inset,
                        y + 5 + stride * i as u16,
                        area.width - inset,
                        1,
                    ),
                    super::review::transfer_path(base, &item.path),
                    FG,
                );
            }
        } else if matches!(
            draft.op,
            Operation::Purge | Operation::Restore | Operation::Remove
        ) {
            self.trash_heading(area, draft, None);
            for (i, item) in draft.sources.iter().take(3).enumerate() {
                self.path(
                    line(y + 3 + i as u16 * stride),
                    &super::files::label(item, false),
                    FG,
                );
            }
        } else {
            if !draft.sources.is_empty() {
                let count = draft.sources.len();
                let scope = if draft.sources.iter().any(|item| item.dir) {
                    "，包含目录及子项"
                } else {
                    ""
                };
                self.text(line(y), &format!("已选 {count} 项{scope}"), STRONG);
                for (i, item) in draft.sources.iter().take(3).enumerate() {
                    y += if i == 0 { 1 } else { stride };
                    self.path(line(y), &item.path, FG);
                }
                y += 1;
            }
            self.tail_text(
                line(y + 1),
                &format!("目标  {}", cloud139::display_path(&draft.target)),
                FG,
            );
        }
        if self.submitting {
            return;
        }
        let message = match draft.op {
            _ if check.conflict.is_some() => "正在核实两端的版本…",
            Operation::Upload => "正在扫描上传来源并检查同名冲突…",
            Operation::Download => "正在检查下载范围、冲突和可用空间…",
            Operation::Sync(_) => "正在比较本地与云端目录…",
            Operation::Restore | Operation::Purge => "正在核实回收站条目…",
            Operation::Remove => "正在核实云端条目…",
            Operation::Mkdir | Operation::Rename => "正在核实目标名称…",
            Operation::SaveShare | Operation::Copy | Operation::Move => {
                "正在核实来源和目标，检查同名冲突…"
            }
        };
        if let Some(error) = &check.error {
            self.text(feedback, error, RED);
        } else {
            self.text(feedback, message, GOLD);
        }
    }
}
