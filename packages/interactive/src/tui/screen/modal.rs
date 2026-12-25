use super::super::app::FileMenu;
use super::{
    App, EDGE, FG, GRAY, Hit, Page, RED, SOFT, STRONG, Screen, details::parent, size, width,
};
use crossterm::event::KeyCode;
use ratatui::{
    layout::Rect,
    style::{Color, Style},
    widgets::{Block, BorderType, Clear},
};

impl Screen<'_, '_> {
    pub(super) fn modal(&mut self, rect: Rect, title: &str, menu: bool) {
        let area = self.frame.area();
        if self.color {
            self.frame
                .buffer_mut()
                .set_style(area, Style::default().fg(EDGE).bg(Color::Reset));
        }
        // 弹窗边框可能穿过汉字或图标，清掉跨界的宽字符。
        let buffer = self.frame.buffer_mut();
        for y in rect.y..rect.bottom() {
            for x in [rect.x, rect.right()] {
                if width(buffer[(x - 1, y)].symbol()) > 1 {
                    buffer[(x - 1, y)].set_symbol(" ");
                    buffer[(x, y)].set_symbol(" ");
                }
            }
        }
        self.frame.render_widget(Clear, rect);
        if self.color {
            self.frame
                .buffer_mut()
                .set_style(rect, Style::default().bg(Color::Rgb(32, 32, 32)).fg(FG));
        }
        self.frame.render_widget(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(self.style(Color::Rgb(137, 137, 137))),
            rect,
        );
        let close = if menu { " Esc × " } else { " × " };
        let w = width(close);
        self.text(
            Rect::new(rect.x + 2, rect.y, rect.width.saturating_sub(w + 5), 1),
            &format!(" {title} "),
            STRONG,
        );
        if self.submitting {
            return;
        }
        self.button(
            Rect::new(rect.right() - w - 2, rect.y, w, 1),
            close,
            Hit::Key(KeyCode::Esc),
            false,
        );
    }

    pub(super) fn nav_menu(&mut self, area: Rect, app: &App) {
        let rect = Rect::new((area.width - 34) / 2, (area.height - 13) / 2, 34, 13);
        self.modal(rect, "菜单", true);
        self.hit(rect, Hit::NavArea);
        for (i, page) in Page::ALL.into_iter().enumerate() {
            let row = Rect::new(rect.x + 2, rect.y + 2 + i as u16 * 2, rect.width - 4, 1);
            if page == app.page {
                self.option(row);
                self.text(Rect::new(row.x + 1, row.y, 1, 1), "›", STRONG);
            }
            self.text(
                Rect::new(rect.x + 6, row.y, rect.width - 10, 1),
                page.title(),
                if page == app.page { STRONG } else { FG },
            );
            self.right(rect.right() - 3, row.y, &(i + 1).to_string(), GRAY);
            self.hit(row, Hit::Nav(page));
        }
    }

    pub(super) fn file_menu(&mut self, area: Rect, menu: &FileMenu) {
        let x = area.x + 3;
        let w = area.width - 6;
        let sub_width = if menu.path_shortcut { w - 16 } else { w };
        if let [item] = menu.items.as_slice() {
            self.subject(Rect::new(x, area.y + 2, w, 2), item, "");
            self.text(
                Rect::new(x, area.y + 3, sub_width, 1),
                &format!("{} · {}", parent(item), size(item)),
                GRAY,
            );
        } else {
            self.text(
                Rect::new(x, area.y + 2, w, 1),
                &format!("已选 {} 项", menu.items.len()),
                STRONG,
            );
            self.path(
                Rect::new(x, area.y + 3, sub_width, 1),
                &menu.directory,
                GRAY,
            );
        }
        if menu.path_shortcut {
            self.button(
                Rect::new(x + w - 14, area.y + 3, 14, 1),
                "e 手动输入路径",
                Hit::Key(KeyCode::Char('e')),
                false,
            );
        }
        let stride = if area.height >= 7 + 2 * menu.actions.len() as u16 {
            2
        } else {
            1
        };
        for (index, &(label, key, code)) in menu.actions.iter().enumerate() {
            let y = area.y + 5 + index as u16 * stride;
            if y >= area.bottom() - 1 {
                break;
            }
            let row = Rect::new(x - 1, y, w + 2, 1);
            let selected = menu.selected == index;
            if selected {
                self.option(row);
                self.text(Rect::new(x, y, 1, 1), "›", STRONG);
            }
            let color = if code == KeyCode::Delete {
                if stride == 2 {
                    self.text(Rect::new(x, y - 1, w, 1), &"─".repeat(w.into()), SOFT);
                }
                RED
            } else if selected {
                STRONG
            } else {
                FG
            };
            self.text(Rect::new(x + 3, y, w - 8, 1), label, color);
            self.right(area.right() - 3, y, key, GRAY);
            self.hit(row, Hit::DialogButton(index));
        }
    }
}
