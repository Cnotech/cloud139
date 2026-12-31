//! 导航分组只占据可见行，展开时保留右侧页面和原选择。
use super::{App, NavItem, Page};
use crossterm::event::KeyCode;

impl App {
    pub(in crate::tui) fn nav_rows(&self) -> impl Iterator<Item = NavItem> + use<> {
        let open = self.more_open;
        [
            NavItem::Page(Page::Files),
            NavItem::Page(Page::Transfers),
            NavItem::Page(Page::Sync),
            NavItem::Page(Page::Trash),
            NavItem::More,
            NavItem::Page(Page::Shares),
            NavItem::Page(Page::Settings),
        ]
        .into_iter()
        .filter(move |&row| open || row != NavItem::Page(Page::Shares))
    }

    pub(in crate::tui) fn current_nav(&self) -> NavItem {
        if self.nav
            && let Some(item) = self.nav_focus
        {
            return item;
        }
        if self.page == Page::Shares && !self.more_open {
            NavItem::More
        } else {
            NavItem::Page(self.page)
        }
    }

    pub(super) fn toggle_more(&mut self) {
        self.tools = None;
        self.more_open = !self.more_open;
        self.nav = true;
        self.nav_focus = Some(if self.more_open {
            NavItem::Page(Page::Shares)
        } else {
            NavItem::More
        });
    }

    pub(super) fn shift_nav(&mut self, delta: isize) {
        let index = self
            .nav_rows()
            .position(|row| row == self.current_nav())
            .unwrap_or(0);
        let next = (index as isize + delta).rem_euclid(self.nav_rows().count() as isize) as usize;
        if let Some(item) = self.nav_rows().nth(next) {
            match item {
                NavItem::More | NavItem::Page(Page::Shares) => self.nav_focus = Some(item),
                NavItem::Page(page) => self.set_page(page),
            }
        }
    }

    pub(super) fn navigation_key(&mut self, key: KeyCode) -> bool {
        use KeyCode::*;
        if let Char(ch) = key {
            if ch == NavItem::More.shortcut() {
                self.toggle_more();
                return true;
            }
            if ch == 'h' {
                self.set_page(Page::Shares);
                self.nav = false;
                return true;
            }
            if let Some(NavItem::Page(page)) = self.nav_rows().find(|row| row.shortcut() == ch) {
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
        if !self.nav {
            return false;
        }
        match key {
            Up => self.shift_nav(-1),
            Down => self.shift_nav(1),
            Left if self.more_open
                && matches!(
                    self.current_nav(),
                    NavItem::More | NavItem::Page(Page::Shares)
                ) =>
            {
                self.toggle_more()
            }
            Enter | Right => match self.current_nav() {
                NavItem::More => self.toggle_more(),
                NavItem::Page(page) => {
                    if self.page != page {
                        self.set_page(page);
                    }
                    self.nav = false;
                }
            },
            Esc => {
                self.nav = false;
                self.more_open = self.page == Page::Shares;
            }
            _ => {}
        }
        true
    }
}
