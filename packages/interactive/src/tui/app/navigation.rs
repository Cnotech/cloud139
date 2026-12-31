//! 主导航固定为六项，分享管理在「更多」的内容区内打开。
use super::{App, Page};
use crossterm::event::KeyCode;

impl Page {
    pub(in crate::tui) const NAV: [Self; 6] = [
        Self::Files,
        Self::Transfers,
        Self::Sync,
        Self::Trash,
        Self::More,
        Self::Settings,
    ];

    pub(in crate::tui) fn nav_item(self) -> Self {
        match self {
            Self::Shares => Self::More,
            page => page,
        }
    }
}

impl App {
    pub(super) fn shift_nav(&mut self, delta: isize) {
        let index = Page::NAV
            .iter()
            .position(|&row| row == self.page.nav_item())
            .expect("当前页面对应一个导航项");
        let next = (index as isize + delta).rem_euclid(Page::NAV.len() as isize) as usize;
        self.set_page(Page::NAV[next]);
    }

    pub(super) fn navigation_key(&mut self, key: KeyCode) -> bool {
        use KeyCode::*;
        match key {
            Char(ch @ '1'..='6') => {
                self.set_page(Page::NAV[ch as usize - '1' as usize]);
                self.nav = false;
            }
            Char('m') if self.nav || !self.wide && self.page != Page::Files => {
                self.tools = None;
                self.nav = !self.nav;
            }
            _ if !self.nav => return false,
            Up | Down => self.shift_nav(if key == Up { -1 } else { 1 }),
            Enter | Right | Esc => self.nav = false,
            _ => {}
        }
        true
    }
}
