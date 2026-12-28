use super::{App, Dialog, Listing, NoticeKind, Page, Request, View};
use cloud139::list::ListOrder;

pub(in crate::tui) const SORTS: [(ListOrder, &str); 4] = [
    (ListOrder::NameAsc, "名称升序"),
    (ListOrder::NameDesc, "名称降序"),
    (ListOrder::ModifiedAsc, "修改时间升序"),
    (ListOrder::ModifiedDesc, "修改时间降序"),
];

pub(in crate::tui) struct SortMenu {
    pub selected: usize,
    pub error: Option<String>,
}

impl App {
    pub(in crate::tui) fn can_sort(&self) -> bool {
        self.page == Page::Files && matches!(self.files.query, View::Directory(_))
    }

    pub(super) fn sort_menu(&mut self) {
        if self.can_sort() && self.sorting.is_none() {
            let selected = SORTS
                .iter()
                .position(|&(order, _)| order == self.order)
                .unwrap();
            self.dialogs.push(Dialog::Sort(SortMenu {
                selected,
                error: None,
            }));
        }
    }

    pub(super) fn activate_sort(&mut self, index: usize) {
        if self.sorting.is_none()
            && let Some(&(order, _)) = SORTS.get(index)
            && let Some(Dialog::Sort(menu)) = self.dialogs.last_mut()
        {
            menu.selected = index;
            self.sort_files(order);
        }
    }

    pub(super) fn sort_files(&mut self, order: ListOrder) {
        if !self.ready() || !self.can_sort() || self.sorting.is_some() {
            return;
        }
        if order == self.order {
            if matches!(self.dialogs.last(), Some(Dialog::Sort(_))) {
                self.close_dialog();
            }
            return;
        }
        if let Some(Dialog::Sort(menu)) = self.dialogs.last_mut() {
            menu.error = None;
        }
        // 独立视图试读第一页，失败或取消时原列表和游标仍可用。
        let view = self.next_id();
        self.sorting = Some((view, order));
        self.outgoing.push(Request::Browse {
            folders_only: false,
            local_filter: None,
            view,
            query: self.files.query.clone(),
            directory_id: self.files.directory_id.clone(),
            order,
            page: 1,
        });
    }

    pub(super) fn finish_sort(&mut self, view: u64, error: Option<&str>) {
        let Some((_, order)) = self.sorting.take_if(|(id, _)| *id == view) else {
            return;
        };
        if let Some(message) = error {
            let message = format!("排序失败，{message}");
            if let Some(Dialog::Sort(menu)) = self.dialogs.last_mut() {
                menu.error = Some(message);
            } else {
                self.notify(NoticeKind::Error, message);
            }
            return;
        }
        self.order = order;
        let mut next = Listing::new(view, self.files.query.clone());
        next.directory_id = self.files.directory_id.clone();
        next.pending = Some(1);
        next.cursor.index = usize::from(self.has_parent());
        next.off_page = self.files.checked_items();
        self.files = next;
        if matches!(self.dialogs.last(), Some(Dialog::Sort(_))) {
            self.close_dialog();
            let label = SORTS.iter().find(|(o, _)| *o == order).unwrap().1;
            self.notify(NoticeKind::Success, format!("已按{label}排列"));
        }
    }
}
