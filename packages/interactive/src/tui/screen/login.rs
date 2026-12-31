use super::{GOLD, GRAY, Hit, RED, Screen, actions::Action};
use crate::tui::app::LoginDialog;
use crate::ui::login::{LoginPanel, Mode, ScanState};
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

impl Screen<'_, '_> {
    pub(super) fn login(&mut self, rect: Rect, login: &LoginDialog) {
        let area = Rect::new(rect.x + 3, rect.y + 2, rect.width - 6, rect.height - 4);
        let mut actions = Vec::new();
        if !login.committing {
            actions.push(Action::new("Esc", "取消", Hit::Key(KeyCode::Esc)));
        }
        if !login.committing && !login.verifying() {
            actions.push(Action::new("F8", "扫码登录", Hit::Key(KeyCode::F(8))));
            actions.push(Action::new("F9", "登录", Hit::Key(KeyCode::F(9))));
        }
        let feedback = self.actions(area, &actions, login.button);
        self.text(
            feedback,
            &login.message,
            if login.failed { RED } else { GOLD },
        );
        let row = |y| Rect::new(area.x, y, area.width, 1);
        if let Some(token) = &login.token {
            self.text(row(area.y), "输入或粘贴移动云盘 Token", GRAY);
            let field = row(area.y + 1);
            if !login.verifying() {
                self.hit(field, Hit::Input);
            }
            self.masked_input(
                field,
                token,
                login.at,
                !login.verifying() && login.button.is_none(),
            );
        }
    }

    pub(super) fn scan_login(&mut self, area: Rect, login: &LoginDialog) {
        let title = if login.initial {
            "扫码登录"
        } else {
            "重新登录"
        };
        let title = if self.emoji {
            format!("📱 {title}")
        } else {
            title.to_owned()
        };
        let error;
        let state = if let ScanState::Failed(message) = &login.scan {
            error = ScanState::Failed(super::clipped(&super::safe(message), 58));
            &error
        } else {
            &login.scan
        };
        let small = ScanState::Failed("请放大窗口以显示二维码".into());
        let make = |state| {
            LoginPanel::new(
                state,
                area.width - 2,
                area.height,
                Mode::Interactive,
                &title,
            )
        };
        let Some(mut panel) = make(state).or_else(|| make(&small)) else {
            return;
        };
        if !self.color {
            panel.monochrome();
        }
        let rect = panel.bounds(area);
        self.backdrop(rect);
        self.frame.render_widget(&panel, rect);
        let Some(buttons) = panel.controls(rect) else {
            return;
        };
        let actions = [
            Action::new("Esc", "取消", Hit::Key(KeyCode::Esc)),
            Action::new("F8", "Token 登录", Hit::Key(KeyCode::F(8))),
            Action::new("r", "刷新二维码", Hit::Key(KeyCode::Char('r'))),
        ];
        let mut right = buttons.right();
        for (i, action) in actions.iter().enumerate().rev() {
            let w = action.columns() + 4;
            let row = if buttons.height > 1 {
                Rect::new(
                    buttons.x + (buttons.width - w) / 2,
                    buttons.y + i as u16,
                    w,
                    1,
                )
            } else {
                right -= w;
                let x = if i == 0 { buttons.x } else { right };
                right = right.saturating_sub(1);
                Rect::new(x, buttons.y, w, 1)
            };
            self.action(row, action, 2, login.button == Some(i));
        }
    }
}
