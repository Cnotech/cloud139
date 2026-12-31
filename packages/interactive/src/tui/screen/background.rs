use super::{FG, GOLD, GRAY, GREEN, Hit, RED, STRONG, Screen, actions::Action, width};
use crate::{protocol::Background, tui::app::Activity};
use ratatui::layout::Rect;

impl Screen<'_, '_> {
    pub(super) fn activity(
        &mut self,
        area: Rect,
        view: &mut Activity,
        records: &[Background],
        local: bool,
        error: Option<&str>,
    ) {
        let buttons = view.actions(records);
        let actions: Vec<_> = buttons
            .iter()
            .map(|&(key, shortcut, label)| Action::new(shortcut, label, Hit::Key(key)))
            .collect();
        let feedback = self.actions(area, &actions, view.button);
        let busy = self.operation_feedback(feedback, error);
        let body = Rect {
            height: feedback.y.saturating_sub(area.y),
            ..area
        };
        if let Some(id) = &view.detail {
            let Some(record) = records.iter().find(|r| r.job == *id) else {
                self.center(body, "记录已移除", GRAY);
                return;
            };
            if record.offset.is_none() {
                if !busy {
                    self.text(feedback, "正在读取详情…", GOLD);
                }
                return;
            }
            let mut lines = vec![format!(
                "{}  ·  {}  ·  共 {} 项",
                record.name(),
                record.status(),
                record.total
            )];
            let summary = record.summary();
            if !summary.is_empty() {
                lines.push(summary);
            }
            lines.push(String::new());
            let separator = if self.row_gap == 0 { "\n" } else { "\n\n" };
            if !record.issues.is_empty() {
                lines.push(record.issues.join(separator));
                if record.unknown > 0
                    && record
                        .issues
                        .iter()
                        .any(|issue| issue.ends_with(crate::store::InvalidRecord::EVIDENCE.0))
                {
                    lines.push(self.evidence_hint(local));
                }
                if record.failed() > 0 {
                    lines.push("请返回原列表，重新核对失败条目后再操作。".into());
                }
                if !record.objects.is_empty() {
                    lines.push("\n".into());
                }
            }
            lines.push(record.objects.join(separator));
            if !busy && record.offset != Some(view.offset) {
                self.text(feedback, "正在加载更多…", GOLD);
            }
            view.max_scroll = self.message(body, &lines, &mut view.scroll, true, false);
            return;
        }
        if records.is_empty() {
            self.center(body, "暂无后台操作", GRAY);
            return;
        }
        let stride = 1 + self.row_gap;
        let capacity = body.height.div_ceil(stride) as usize;
        view.cursor.fit(records.len(), capacity);
        for (offset, record) in records
            .iter()
            .skip(view.cursor.top)
            .take(capacity)
            .enumerate()
        {
            let index = view.cursor.top + offset;
            let y = body.y + offset as u16 * stride;
            let row = Rect::new(body.x, y, body.width, 1);
            let selected = index == view.cursor.index && view.button.is_none();
            if selected {
                self.highlight(row);
            }
            let color = if record.unknown > 0 {
                GOLD
            } else if record.failed() > 0 {
                RED
            } else if record.pending == 0 {
                GREEN
            } else {
                FG
            };
            let status = format!(
                "{}   {} / {} 项",
                record.status(),
                record.total - record.pending,
                record.total
            );
            let name = format!("{} {}", if selected { "›" } else { " " }, record.name());
            self.text(Rect::new(row.x, y, 15, 1), &name, STRONG);
            self.text(
                Rect::new(
                    row.x + 16,
                    y,
                    row.width.saturating_sub(18 + width(&status)),
                    1,
                ),
                &record.label,
                GRAY,
            );
            self.right(row.right(), y, &status, color);
            self.hit(row, Hit::BackgroundRow(index));
        }
        if !busy && records.len() > capacity {
            self.right(
                body.right(),
                feedback.y,
                &format!("↑↓ 滚动  {} / {}", view.cursor.index + 1, records.len()),
                GRAY,
            );
        }
    }
}
