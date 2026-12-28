use super::{App, Cursor, Dialog, Listing, Picker, Row, View, picker_parent};
use crate::name_filter::{MAX_FILTER_CHARS, name_filter};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(in crate::tui) struct PickerFilter {
    pub text: String,
    cursor: Cursor,
    indices: Vec<usize>,
    // 本地大目录交给服务主机按名称快照筛选。首屏到达之前仍可浏览已加载的匹配项。
    pub(super) local: Option<Listing>,
    due: Option<Instant>,
}

impl Picker {
    pub(in crate::tui) fn filtering(&self) -> bool {
        !self.filter.text.is_empty()
    }

    pub(in crate::tui) fn visible_list(&self) -> &Listing {
        self.filter.local.as_ref().unwrap_or(&self.listing)
    }

    pub(in crate::tui) fn cursor_mut(&mut self) -> &mut Cursor {
        if self.filtering() {
            &mut self.filter.cursor
        } else {
            &mut self.listing.cursor
        }
    }

    pub(in crate::tui) fn match_count(&self) -> usize {
        // 原列表可能已读过多页，服务主机返回第一页时不能让后面的匹配项消失。
        let loaded = self
            .filter
            .local
            .as_ref()
            .map_or(0, |list| list.items.len());
        loaded.max(self.filter.indices.len())
    }

    pub(in crate::tui) fn row_count(&self) -> usize {
        if self.filtering() {
            self.match_count() + usize::from(self.visible_list().more)
        } else {
            self.listing.count(picker_parent(self))
        }
    }

    pub(in crate::tui) fn row(&self, index: usize) -> Option<Row<'_>> {
        if !self.filtering() {
            return self.listing.row(index, picker_parent(self));
        }
        if let Some(item) = self
            .filter
            .local
            .as_ref()
            .and_then(|list| list.items.get(index))
        {
            return Some(Row::Entry(item));
        }
        if let Some(&i) = self.filter.indices.get(index) {
            return self.listing.items.get(i).map(Row::Entry);
        }
        (self.visible_list().more && index == self.match_count()).then_some(Row::More)
    }

    pub(super) fn focused_row(&self) -> Option<Row<'_>> {
        self.row(if self.filtering() {
            self.filter.cursor.index
        } else {
            self.listing.cursor.index
        })
    }

    pub(super) fn filter_appended(&mut self, start: usize) {
        if !self.filtering() || self.filter.local.is_some() {
            return;
        }
        let matches = name_filter(&self.filter.text);
        self.filter.indices.extend(
            self.listing
                .items
                .iter()
                .enumerate()
                .skip(start)
                .filter_map(|(i, item)| matches(&item.name).then_some(i)),
        );
    }

    pub(super) fn clear_filter(&mut self) {
        let focus = match self.focused_row() {
            Some(Row::Entry(item)) => self
                .listing
                .items
                .iter()
                .position(|entry| entry.path == item.path),
            _ => None,
        };
        self.filter = PickerFilter::default();
        self.button = None;
        if let Some(i) = focus {
            self.listing.cursor.index = i + usize::from(picker_parent(self));
        }
    }

    pub(super) fn append_filter(&mut self, chars: impl Iterator<Item = char>) {
        let mut text = self.filter.text.clone();
        let remaining = MAX_FILTER_CHARS.saturating_sub(text.chars().count());
        text.extend(
            chars
                .filter(|ch| !ch.is_control() && *ch != ' ')
                .take(remaining),
        );
        self.set_filter(text);
    }

    pub(super) fn erase_filter_char(&mut self) {
        let mut text = self.filter.text.clone();
        text.pop();
        self.set_filter(text);
    }

    fn set_filter(&mut self, text: String) {
        if text == self.filter.text {
            return;
        }
        if text.is_empty() {
            self.clear_filter();
            return;
        }
        self.button = None;
        self.filter = PickerFilter {
            text,
            due: Some(Instant::now() + Duration::from_millis(120)),
            ..Default::default()
        };
        self.filter_appended(0);
    }

    pub(super) fn advance(&mut self, delta: isize) -> Option<(u64, u32)> {
        if !self.filtering() {
            return self.listing.advance(delta, picker_parent(self));
        }
        let count = self.row_count();
        self.filter.cursor.shift(delta, count);
        let list = self.visible_list();
        (delta > 0
            && self.filter.cursor.index + 5 >= count
            && list.more
            && list.pending.is_none()
            && list.error.is_none()
            && self.filter.local.is_some())
        .then_some((list.id, list.page + 1))
    }
}

impl App {
    // 输入立即过滤，只有追加请求等待短暂停顿。每次至多读取一页，旧视图不再派发。
    pub(in crate::tui) fn flush_picker_filter(&mut self, now: Instant) {
        let Some(Dialog::Picker(p)) = self.dialogs.last() else {
            return;
        };
        if !p.filtering()
            || p.chosen.is_some()
            || p.filter.due.is_some_and(|due| now < due)
            || !p.listing.more
            || p.listing.pending.is_some()
            || !self.ready()
        {
            return;
        }
        if let Some(list) = &p.filter.local {
            if list.more
                && list.pending.is_none()
                && list.error.is_none()
                && list.items.len() < p.filter.indices.len()
            {
                self.browse(list.id, list.page + 1);
            }
        } else if matches!(p.listing.query, View::Local(_)) {
            let id = self.next_id();
            let Some(Dialog::Picker(p)) = self.dialogs.last_mut() else {
                return;
            };
            let mut list = Listing::new(id, p.listing.query.clone());
            list.more = true;
            p.filter.local = Some(list);
            self.browse(id, 1);
        } else if p.listing.error.is_none() {
            self.browse(p.listing.id, p.listing.page + 1);
        }
    }
}
