use super::super::app::FileMenu;
use super::{App, EDGE, FG, GRAY, Hit, Page, RED, STRONG, Screen, width};
use crossterm::event::KeyCode;
use ratatui::{
    layout::Rect,
    style::{Color, Style},
    widgets::{Block, BorderType, Clear},
};

impl Screen<'_, '_> {
    pub(super) fn backdrop(&mut self, rect: Rect) {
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
    }

    pub(super) fn modal(&mut self, rect: Rect, title: &str, menu: bool) {
        self.backdrop(rect);
        self.frame.render_widget(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(self.style(Color::Rgb(137, 137, 137))),
            rect,
        );
        let close = " Esc × ";
        let w = width(close);
        self.text(
            Rect::new(rect.x + 2, rect.y, rect.width.saturating_sub(w + 5), 1),
            &format!(" {title} "),
            STRONG,
        );
        if !menu || self.submitting {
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
        let stride = 1 + self.row_gap;
        let height = 5 + (Page::ALL.len() as u16 - 1) * stride;
        let rect = Rect::new(
            (area.width - 34) / 2,
            (area.height - height) / 2,
            34,
            height,
        );
        self.modal(rect, "菜单", true);
        self.hit(rect, Hit::NavArea);
        for (i, page) in Page::ALL.into_iter().enumerate() {
            let row = Rect::new(
                rect.x + 2,
                rect.y + 2 + i as u16 * stride,
                rect.width - 4,
                1,
            );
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
        let mut y = area.y + 2;
        if menu.directory_start > 0 {
            let label = match menu.items.as_slice() {
                [item] => format!(
                    "{}  {}",
                    if item.dir {
                        "选中目录"
                    } else {
                        "选中文件"
                    },
                    super::files::label(item, false)
                ),
                items => format!("已选 {} 项", items.len()),
            };
            self.text(Rect::new(x, y, w, 1), &label, STRONG);
            y += 2;
        }
        let groups = menu.directory_start > 0 && menu.directory_start < menu.actions.len();
        for (index, &(label, key, code)) in menu.actions.iter().enumerate() {
            if index == menu.directory_start {
                if groups {
                    self.divider(Rect::new(x, y, w, 1), y);
                    y += 1;
                }
                self.text(Rect::new(x, y, 10, 1), "当前目录", GRAY);
                self.tail_text(Rect::new(x + 10, y, w - 10, 1), &menu.directory, STRONG);
                y += 2;
            } else if index > 0 {
                y += self.row_gap;
            }
            let row = Rect::new(x - 1, y, w + 2, 1);
            let selected = menu.selected == index;
            if selected {
                self.option(row);
                self.text(Rect::new(x, y, 1, 1), "›", STRONG);
            }
            let color = if code == KeyCode::Delete {
                RED
            } else if selected {
                STRONG
            } else {
                FG
            };
            self.text(Rect::new(x + 3, y, w - 8, 1), label, color);
            self.right(area.right() - 3, y, key, GRAY);
            self.hit(row, Hit::DialogButton(index));
            y += 1;
        }
        let inner = Rect::new(x, area.y + 2, w, area.height - 4);
        let divider = self.actions(
            inner,
            &[super::actions::Action::new(
                "Esc",
                "关闭",
                Hit::Key(KeyCode::Esc),
            )],
            (menu.selected == menu.actions.len()).then_some(0),
        );
        if let Some(notice) = &menu.notice {
            self.notice(Rect::new(x, divider - 1, w, 1), notice);
        }
    }
}
