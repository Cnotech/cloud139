use super::{FG, GOLD, GRAY, Hit, STRONG, Screen, actions::Action};
use crate::tui::app::Relogin;
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

impl Screen<'_, '_> {
    pub(super) fn relogin(&mut self, rect: Rect, login: &Relogin) {
        if login.committing {
            self.center(rect, &login.message, FG);
            return;
        }
        let manual = login.token.is_some();
        let compact = !manual && rect.height < 29;
        let pad = if compact { 1 } else { 2 };
        let area = Rect::new(
            rect.x + 3,
            rect.y + pad,
            rect.width - 6,
            rect.height - 2 * pad,
        );
        let mut actions = vec![Action::new("Esc", "取消", Hit::Key(KeyCode::Esc))];
        if !login.verifying() {
            actions.push(Action::new(
                "F8",
                if manual {
                    "扫码登录"
                } else {
                    "Token 登录"
                },
                Hit::Key(KeyCode::F(8)),
            ));
            actions.push(if manual {
                Action::new("F9", "登录", Hit::Key(KeyCode::F(9)))
            } else {
                Action::new("r", "刷新二维码", Hit::Key(KeyCode::Char('r')))
            });
        }
        let divider = self.actions(area, &actions, login.button);
        let ink = if login.failed { GOLD } else { GRAY };
        let row = |y| Rect::new(area.x, y, area.width, 1);
        if let Some(token) = &login.token {
            self.text(row(area.y), "输入或粘贴移动云盘 Token", GRAY);
            let field = row(area.y + 1);
            let room = usize::from(field.width - 2);
            let before = token[..login.at].chars().count().min(room - 1);
            let length = (before + token[login.at..].chars().count()).min(room);
            if !login.verifying() {
                self.hit(field, Hit::Input);
                if login.button.is_none() {
                    self.highlight(field);
                    self.frame
                        .set_cursor_position((field.x + 1 + before as u16, field.y));
                }
            }
            self.text(field, &format!(" {}", "•".repeat(length)), STRONG);
            self.text(row(divider - 1), &login.message, ink);
        } else if let Some(lines) = &login.qr {
            self.center(row(area.y), "请使用移动云盘 App 扫码", FG);
            // 小终端将分隔线和空行让给二维码及状态，按钮仍贴底。
            let status = if compact { divider + 1 } else { divider - 1 };
            if compact {
                self.text(row(divider), &" ".repeat(area.width.into()), FG);
            }
            self.qr_code(
                Rect::new(area.x, area.y + 1, area.width, status - area.y - 1),
                lines,
            );
            self.center(row(status), &login.message, ink);
        } else {
            self.center(
                Rect {
                    height: divider - area.y,
                    ..area
                },
                &login.message,
                ink,
            );
        }
    }
}
