use super::{FG, GOLD, GRAY, RED, STRONG, Screen};
use crate::tui::app::ExitPrompt;
use ratatui::layout::Rect;

impl ExitPrompt {
    fn footer_rows(&self) -> u16 {
        u16::from(self.impact.is_some()) * 2 + u16::from(self.disconnect && self.peer.is_none())
    }

    pub(super) fn height(&self, gap: u16) -> u16 {
        let rules = self.rules.len().min(usize::from(u16::MAX / 3)) as u16;
        // 边框与操作栏占 7 行，正文末尾留一行。长清单只滚动规则名称。
        8 + u16::from(!self.heading.is_empty())
            + u16::from(self.peer.is_some())
            + u16::from(!self.heading.is_empty() && self.has_activity())
            + u16::from(!self.transfers.is_empty())
            + u16::from(self.background > 0)
            + u16::from(rules > 0)
            + rules
            + rules.saturating_sub(1) * gap
            + self.footer_rows()
    }
}

impl Screen<'_, '_> {
    pub(super) fn exit_prompt(&mut self, area: Rect, prompt: &ExitPrompt, scroll: &mut usize) {
        let row = |y| Rect::new(area.x, y, area.width, 1);
        let mut y = area.y;
        if !prompt.heading.is_empty() {
            let ink = if prompt.disconnect && prompt.peer.is_some() {
                RED
            } else {
                STRONG
            };
            self.text(row(y), &prompt.heading, ink);
            y += 1;
            if let Some(peer) = &prompt.peer {
                self.text(row(y), &format!("服务端  {peer}"), GRAY);
                y += 1;
            }
            y += u16::from(prompt.has_activity());
        }
        if !prompt.transfers.is_empty() {
            self.text(row(y), &format!("传输任务    {}", prompt.transfers), FG);
            self.text(row(y), "传输任务", GRAY);
            y += 1;
        }
        if prompt.background > 0 {
            self.text(
                row(y),
                &format!("后台操作    {} 个尚未结束", prompt.background),
                FG,
            );
            self.text(row(y), "后台操作", GRAY);
            y += 1;
        }
        let footer = area.bottom() - 1 - prompt.footer_rows();
        if !prompt.rules.is_empty() {
            self.text(row(y), "以下同步任务正在运行中：", STRONG);
            y += 1;
            let stride = 1 + self.row_gap;
            let space = footer.saturating_sub(y);
            let more = prompt.rules.len() > usize::from(space.div_ceil(stride));
            let capacity = usize::from(space.saturating_sub(u16::from(more)).div_ceil(stride));
            *scroll = (*scroll).min(prompt.rules.len().saturating_sub(capacity));
            for (index, name) in prompt.rules.iter().skip(*scroll).take(capacity).enumerate() {
                self.text(row(y + index as u16 * stride), &format!("• {name}"), FG);
            }
            if more {
                self.right(
                    area.right(),
                    footer - 1,
                    &format!("↑↓ 滚动  {} / {}", *scroll + capacity, prompt.rules.len()),
                    GRAY,
                );
            }
        }
        if let Some(impact) = prompt.impact {
            self.text(row(footer + 1), impact, GOLD);
        }
        if prompt.disconnect && prompt.peer.is_none() {
            self.text(
                row(area.bottom() - 2),
                "当前服务端的所有会话都会断开。",
                GRAY,
            );
        }
    }
}
