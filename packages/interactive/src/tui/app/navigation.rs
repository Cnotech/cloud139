//! 导航当前行与主面板共用页面，展开状态只决定子项是否可见。
use super::{App, Page};
use crossterm::event::KeyCode;

impl App {
    pub(in crate::tui) fn nav_rows(&self) -> impl Iterator<Item = Page> + use<> {
        let open = self.more_open;
        [
            Page::Files,
            Page::Transfers,
            Page::Sync,
            Page::Trash,
            Page::More,
            Page::Shares,
            Page::Settings,
        ]
        .into_iter()
        .filter(move |&row| open || row != Page::Shares)
    }

    pub(super) fn toggle_more(&mut self) {
        self.more_open = !self.more_open;
        self.nav = true;
        self.set_page(if self.more_open {
            Page::Shares
        } else {
            Page::More
        });
    }

    pub(super) fn shift_nav(&mut self, delta: isize) {
        let index = self
            .nav_rows()
            .position(|row| row == self.page)
            .unwrap_or(0);
        let next = (index as isize + delta).rem_euclid(self.nav_rows().count() as isize) as usize;
        if let Some(page) = self.nav_rows().nth(next) {
            self.set_page(page);
        }
    }

    pub(super) fn navigation_key(&mut self, key: KeyCode) -> bool {
        use KeyCode::*;
        if let Char(ch) = key {
            if Some(ch) == Page::More.shortcut() {
                self.toggle_more();
                return true;
            }
            if let Some(page) = self.nav_rows().find(|row| row.shortcut() == Some(ch)) {
                self.set_page(page);
                self.nav = false;
                return true;
            }
            if ch == 'm' && (self.nav || !self.wide && self.page != Page::Files) {
                self.tools = None;
                self.nav = !self.nav;
                return true;
            }
        }
        if !self.nav && self.page != Page::More {
            return false;
        }
        match key {
            Up | Down => {
                self.nav = true;
                self.shift_nav(if key == Up { -1 } else { 1 });
            }
            Left if self.more_open && matches!(self.page, Page::More | Page::Shares) => {
                self.toggle_more()
            }
            Left => self.nav = true,
            Enter | Right if self.page == Page::More => {
                self.nav = true;
                self.set_page(Page::Shares);
            }
            Enter | Right | Esc => self.nav = false,
            _ => {}
        }
        true
    }
}
