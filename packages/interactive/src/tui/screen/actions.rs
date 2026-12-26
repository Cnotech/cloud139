use super::{FG, GRAY, Hit, RED, SOFT, STRONG, Screen, width};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
};

pub(super) struct Action<'a> {
    key: &'a str,
    label: &'a str,
    hit: Hit,
    danger: bool,
}

impl<'a> Action<'a> {
    pub(super) fn new(key: &'a str, label: &'a str, hit: Hit) -> Self {
        debug_assert!(!key.is_empty(), "弹窗按钮缺少快捷键：{label}");
        Self {
            key,
            label,
            hit,
            danger: false,
        }
    }
    pub(super) fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
    fn columns(&self) -> u16 {
        width(self.key) + 1 + width(self.label)
    }
}

impl Screen<'_, '_> {
    pub(super) fn divider(&mut self, area: Rect, y: u16) {
        self.text(
            Rect::new(area.x, y, area.width, 1),
            &"─".repeat(area.width.into()),
            SOFT,
        );
    }

    // 关闭、取消和返回固定在左侧。操作较多时先收紧留白，再按焦点顺序换行。
    // 返回分隔线位置，供正文计算可用高度。
    pub(super) fn actions(
        &mut self,
        area: Rect,
        actions: &[Action<'_>],
        selected: Option<usize>,
    ) -> u16 {
        if self.submitting {
            let divider = area.bottom() - 3;
            self.divider(area, divider);
            let status = self.purge_status.take();
            self.right(
                area.right(),
                area.bottom() - 1,
                status.as_deref().unwrap_or("正在提交…"),
                STRONG,
            );
            return divider;
        }
        let needed = actions.iter().map(|a| a.columns() + 5).sum::<u16>();
        let pad = if needed <= area.width + 1 { 2 } else { 1 };
        let mut rows = vec![(0, 0u16)];
        for (index, action) in actions.iter().enumerate() {
            let columns = (action.columns() + pad * 2).min(area.width);
            let (_, used) = rows.last_mut().unwrap();
            if *used > 0 && *used + columns + 1 > area.width {
                rows.push((index, columns));
            } else {
                *used += columns + u16::from(*used != 0);
            }
        }
        let first = area.bottom().saturating_sub(rows.len() as u16).max(area.y);
        let divider = first.saturating_sub(2).max(area.y);
        self.divider(area, divider);
        for (i, &(start, used)) in rows.iter().enumerate() {
            let end = rows.get(i + 1).map_or(actions.len(), |row| row.0);
            let mut x = area.right() - used;
            let y = first + i as u16;
            if y >= area.bottom() {
                break;
            }
            for (j, action) in actions.iter().enumerate().take(end).skip(start) {
                let w = (action.columns() + pad * 2).min(area.width);
                let start = if j == 0 && action.key == "Esc" {
                    area.x
                } else {
                    x
                };
                let rect = Rect::new(start, y, w, 1);
                let color = if action.danger { RED } else { STRONG };
                let value = format!("{} {}", action.key, action.label);
                if selected == Some(j) {
                    let style = if self.color {
                        Style::default()
                            .fg(Color::Rgb(23, 23, 23))
                            .bg(color)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().add_modifier(Modifier::REVERSED)
                    };
                    self.line(
                        rect,
                        Line::styled(format!("{:p$}{value}", "", p = pad as usize), style),
                    );
                } else {
                    let mut text = Rect::new(rect.x + pad, y, w.saturating_sub(2 * pad), 1);
                    self.text(text, &value, if action.danger { RED } else { FG });
                    text.width = text.width.min(width(action.key));
                    self.text(text, action.key, GRAY);
                }
                self.hit(rect, action.hit);
                x += w + 1;
            }
        }
        divider
    }
}
