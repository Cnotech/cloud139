use super::{Account, App, Dialog, Listing, Page, Request, State, View};
use crate::protocol::{Event, PLAN_PAGE};

// 目录只显示直属条目。改名、移动或删除祖先时也须重新解析当前路径。
fn affected(view: &View, paths: &[String]) -> bool {
    if paths.is_empty() {
        return true;
    }
    let View::Directory(dir) = view else {
        return true;
    };
    paths.iter().any(|path| {
        !path.starts_with('/')
            || dir == path
            || dir
                .strip_prefix(path)
                .is_some_and(|rest| rest.starts_with('/'))
            || path
                .rsplit_once('/')
                .is_some_and(|(parent, _)| parent == dir.trim_end_matches('/'))
    })
}

impl Account {
    pub(in crate::tui) fn records_unavailable(&self) -> bool {
        matches!(self, Account::Invalid(reason) if crate::store::InvalidRecord::blocks_view(reason))
    }
}

impl App {
    pub(super) fn flush_refresh(&mut self, now: std::time::Instant) {
        if !(self.files_due || self.trash_due || self.quota_due)
            || !self.ready()
            || self.refresh_due.is_some_and(|due| now < due)
        {
            return;
        }
        let before = self.outgoing.len();
        if self.files_due && self.files.pending.is_none() && self.sorting.is_none() {
            self.refresh_files();
        }
        if std::mem::take(&mut self.quota_due) {
            self.outgoing.push(Request::Quota);
        }
        if self.trash_due && self.trash.pending.is_none() {
            self.refresh_trash();
        }
        if self.outgoing.len() > before {
            self.refresh_due = Some(now + std::time::Duration::from_secs(1));
        }
    }

    pub(in crate::tui) fn receive(&mut self, event: Event) {
        // 高级配置和子表单位于扫描弹窗上方，异步结果只更新底层草稿。
        if matches!(
            event,
            Event::Preview(_) | Event::Error(_) | Event::PrepareCancelled
        ) && let Some(index) = self
            .dialogs
            .iter()
            .position(|d| matches!(d, Dialog::Advanced(_)))
        {
            let mut stack = self.dialogs.split_off(index);
            self.receive(event);
            self.dialogs.append(&mut stack);
            return;
        }
        if self.cancelling {
            match event {
                Event::Preview(plan) => {
                    self.outgoing.push(Request::Discard(plan.id));
                    return;
                }
                Event::Error(_) => return,
                _ => {}
            }
        }
        match event {
            Event::ServerStopping => self.quit = Some(super::Quit::ServerStopping),
            Event::Heartbeat => {}
            Event::Connected {
                peer,
                server_version,
                config_path,
                home_dir,
                local,
            } => {
                self.peer = peer;
                let server = crate::tui::version::ServerVersion::new(server_version);
                if !server.matches_client() {
                    log::debug!(target: "cloud139::debug",
                        "客户端与服务端版本不一致 event=version_mismatch client_version={} server_version={}",
                        crate::tui::version::CURRENT, server.display);
                }
                self.server_version = Some(server);
                self.config_path = Some(config_path);
                self.local = local;
                self.default_download = if local {
                    self.initial_local()
                } else {
                    home_dir.unwrap_or_default()
                };
            }
            Event::Disconnected(message) => self.disconnected(&message),
            Event::Fatal(message) => {
                self.reset_submission();
                self.disconnected(&message);
                self.fatal = Some(message);
            }
            Event::Snapshot {
                epoch,
                account,
                username,
                state,
            } => self.snapshot(epoch, account, username, state),
            Event::Share { id, reply } => self.share_reply(id, reply),
            Event::Quota { used, total } => self.quota = Some((used, total)),
            Event::Login { id, status } => self.login_update(id, status),
            Event::Page {
                view,
                path,
                page,
                mut items,
                more,
                total,
            } => {
                if page == 1 {
                    self.finish_sort(view, None);
                }
                let order = self.order;
                let files_parent = self.has_parent();
                let files_id = self.files.id;
                let invalidated = (view == files_id && self.files_due)
                    || (view == self.trash.id && self.trash_due);
                let picker = self
                    .dialogs
                    .iter()
                    .enumerate()
                    .find_map(|(i, dialog)| match dialog {
                        Dialog::Picker(picker) if picker.listing.id == view => {
                            Some((i, picker.is_source()))
                        }
                        _ => None,
                    });
                let mut parent = files_parent;
                let Some(listing) = self.find_view(view) else {
                    return;
                };
                if listing.pending != Some(page) {
                    return;
                }
                // 选择目标只展示目录，选择上传来源则同时展示文件。
                if let View::Local(_) = &listing.query {
                    parent = super::service_path::service_parent(&path).is_some();
                } else if view != files_id {
                    parent = matches!(&listing.query, View::Directory(_)) && path != "/";
                }
                if page == 1 {
                    listing.items.clear();
                    listing.checked.clear();
                    if view == files_id && matches!(listing.query, View::Directory(_)) {
                        listing.order = order;
                    }
                    listing.stale = invalidated;
                }
                let manual = listing.refresh.take().is_some();
                listing.path = path;
                listing.pending = None;
                listing.error = None;
                listing.more = more;
                listing.page = page;
                listing.total = total;
                let extra = usize::from(parent);
                if matches!(picker, Some((_, false))) {
                    items.retain(|item| item.dir);
                }
                if page == 1 && picker.is_some() && !items.is_empty() {
                    listing.cursor.index = extra;
                }
                listing.restore_sorted_selection(&items, more);
                let start = listing.items.len();
                for (index, item) in items.iter().enumerate() {
                    if listing.restoring.is_empty() && listing.anchor.is_none() {
                        break;
                    }
                    if listing.restoring.remove(&item.id) {
                        listing.checked.insert(item.id.clone());
                    }
                    if listing.anchor.as_ref().is_some_and(|anchor| {
                        anchor == &item.id
                            || anchor.strip_prefix("path:") == Some(item.path.as_str())
                    }) {
                        listing.cursor.index = start + index + extra;
                        listing.anchor = None;
                    }
                }
                let empty = items.is_empty();
                listing.items.append(&mut items);
                if let Some((index, _)) = picker {
                    if let Dialog::Picker(p) = &mut self.dialogs[index] {
                        p.filter_appended(start);
                        if empty && more && !p.filtering() {
                            self.browse(view, page + 1);
                        }
                    }
                    return;
                }
                if empty
                    && more
                    && !listing
                        .anchor
                        .as_ref()
                        .is_some_and(|v| v.starts_with("path:"))
                {
                    self.browse(view, page + 1);
                    return;
                }
                if view == files_id
                    && listing
                        .anchor
                        .as_ref()
                        .is_some_and(|anchor| anchor.starts_with("path:"))
                {
                    if more && page < 100 {
                        self.browse(view, page + 1);
                    } else if more {
                        self.notify(
                            super::NoticeKind::Warning,
                            "目标在后续页，继续加载以查找此项目",
                        );
                    } else {
                        self.notify(
                            super::NoticeKind::Warning,
                            "目录中未确认该搜索结果，请刷新搜索",
                        );
                    }
                }
                if manual && self.current_view(view) {
                    self.notify(super::NoticeKind::Success, "已刷新");
                }
            }
            Event::PrepareCancelled => {
                self.cancelling = false;
                if matches!(self.dialogs.last(),Some(Dialog::Checking(check)) if matches!(check.draft.op,crate::protocol::Operation::Sync(_)) && check.error.is_none())
                {
                    self.retry_check();
                }
            }
            Event::PageError { view, message } => {
                self.finish_sort(view, Some(&message));
                if let Some(listing) = self.find_view(view)
                    && listing.pending.take().is_some()
                {
                    let manual = listing.refresh.take().is_some();
                    listing.error = Some(message.clone());
                    if manual && self.current_view(view) {
                        self.notify(super::NoticeKind::Error, format!("刷新失败，{message}"));
                    }
                }
            }
            Event::PreviewPage {
                plan: id,
                offset,
                rows,
            } => {
                if matches!(self.dialogs.last(), Some(Dialog::Checking(_))) {
                    self.verify_page(id, offset, rows);
                    return;
                }
                if let Some(Dialog::Review {
                    plan,
                    cursor,
                    button,
                    loading,
                    ..
                }) = self.dialogs.last_mut()
                    && plan.id == id
                    && *loading == Some(offset)
                {
                    *loading = None;
                    if !offset.is_multiple_of(PLAN_PAGE)
                        || offset >= plan.metrics.len()
                        || rows.len() != PLAN_PAGE.min(plan.metrics.len() - offset)
                    {
                        self.dialog_error = Some("预览页不完整，请重新检查".into());
                        return;
                    }
                    if offset != plan.rows.len() {
                        self.dialog_error = Some("预览不连续，请重新检查".into());
                        return;
                    }
                    plan.rows.extend(rows);
                    cursor.shift(0, plan.rows.len());
                    *button = 0;
                }
            }
            Event::Preview(plan) => self.preview_ready(plan),
            Event::Receipt {
                id,
                accepted,
                background,
                message,
            } => {
                self.receipt(&id, accepted, message);
                if accepted && let Some(record) = background {
                    if record.op == crate::protocol::Operation::SaveShare
                        && let Some(panel) = self.share.as_mut().filter(|p| p.browsing())
                    {
                        panel.saving.insert(record.job.clone());
                    }
                    if record.op == crate::protocol::Operation::Mkdir
                        && self.share.as_ref().is_some_and(|p| p.browsing())
                        && let Some(Dialog::Picker(picker)) = self.dialogs.last_mut()
                    {
                        picker.creating = Some(record.job.clone());
                        picker.button = None;
                    }
                    self.accept_background(record);
                }
            }
            Event::Error(message) => self.check_failed(message),
        }
    }

    fn snapshot(&mut self, epoch: u64, account: Account, username: Option<String>, state: State) {
        let was_connected = self.connected;
        let epoch_changed = self.epoch != Some(epoch);
        let was_ready = self.account == Account::Ready;
        let restored = self.epoch.is_some() && !was_connected && was_ready;
        let first = !was_connected || epoch_changed || self.account != account;
        if !first && self.account == account && state.revision < self.revision {
            return;
        }
        if first {
            self.share = None;
            self.share_kinds.clear();
            if (epoch_changed || account != Account::Ready) && self.page == Page::Shares {
                self.page = Page::Files;
            }
            self.clipboard = None;
            self.outgoing
                .retain(|r| !matches!(r, Request::Share { .. } | Request::PrepareShare { .. }));
            self.sorting = None;
            self.pending_tasks = None;
        } else if let Some(query) = &self.pending_tasks {
            if &state.totals.query != query {
                return;
            }
            if self.loading_filter() {
                self.tasks.clear();
                self.transfer = Default::default();
            }
            self.pending_tasks = None;
        } else if state.totals.query != self.totals.query {
            return;
        }
        let saved = self.dialogs.iter().find_map(|dialog| match dialog {
            Dialog::Login(login) if login.committing && login.pending.is_none() => {
                Some(login.initial)
            }
            _ => None,
        });
        if epoch_changed || !was_connected || (first && account.records_unavailable()) {
            self.created_rule = None;
            self.filter = super::Filter::All;
            self.transfer = Default::default();
            if saved.is_none()
                || !matches!(&account, Account::Invalid(reason) if reason == crate::protocol::VERIFYING_ACCOUNT)
            {
                self.dialogs.clear();
            }
            self.reset_submission();
            self.back.clear();
            self.quota = None;
            self.files_due = false;
            self.trash_due = false;
            self.quota_due = false;
            self.refresh_due = None;
            self.rule_scope = None;
            self.tasks.clear();
            self.rates = Default::default();
            self.rules.clear();
            let files_id = self.next_id();
            self.files = Listing::new(files_id, View::Directory("/".into()));
            let trash_id = self.next_id();
            self.trash = Listing::new(trash_id, View::Trash);
        }
        if first {
            self.message.clear();
            self.background_notice = None;
            self.notice = None;
        }
        self.connected = true;
        self.epoch = Some(epoch);
        self.account = account;
        self.username = username;
        let old_task = self
            .filtered_tasks()
            .nth(self.transfer.index)
            .map(|task| task.id.clone());
        let old_rule = self.rules.get(self.sync.index).map(|rule| rule.id.clone());
        // 完成通知独立于当前筛选和页码。翻历史页不会触发云端刷新。
        let previous = self.totals.files_changed;
        let files_changed = state.totals.files_changed != self.totals.files_changed;
        let trash_changed = state.totals.trash_changed != self.totals.trash_changed;
        if self.account == Account::Ready && !epoch_changed && was_ready {
            self.update_background(&state.totals.background);
        }
        self.totals = state.totals;
        self.revision = state.revision;
        self.limit = state.limit;
        self.rates.update(&state.tasks, std::time::Instant::now());
        self.tasks = state.tasks;
        self.refresh_task_detail();
        if self.tasks.is_empty() && self.totals.query.page > 0 && self.ready() {
            self.task_page(0);
        }
        // 只调整当前页显示顺序，同组保留服务端优先级，焦点仍按任务标识恢复。
        self.tasks.sort_by_key(|task| {
            use super::Status::*;
            match task.status {
                Running => 0,
                Waiting => 1,
                Paused => 2,
                Unknown => 3,
                Failed => 4,
                Skipped if task.evidence.blocked => 6,
                Skipped => 5,
                Deferred => 7,
                Done => 8,
                Cancelled => 9,
            }
        });
        self.rules = state.rules;
        self.rules.sort_by_key(|rule| rule.paused);
        self.refresh_rules();
        if let Some(id) = old_task {
            let index = self.filtered_tasks().position(|task| task.id == id);
            if let Some(index) = index {
                self.transfer.index = index;
            }
        }
        if let Some(index) =
            old_rule.and_then(|id| self.rules.iter().position(|rule| rule.id == id))
        {
            self.sync.index = index;
        }
        if let Some(name) = &self.created_rule
            && let Some(i) = self.rules.iter().rposition(|r| r.spec.name == *name)
        {
            self.sync.index = i;
            self.created_rule = None;
        }
        match &self.account {
            Account::Ready if first => {
                if std::mem::take(&mut self.share_unconfirmed) {
                    self.notify(
                        super::NoticeKind::Warning,
                        "断线前的分享操作结果未确认，请核对发出的分享，勿重复提交",
                    );
                } else if saved == Some(false) {
                    self.notify(super::NoticeKind::Success, "已重新登录");
                } else if restored {
                    self.notify(super::NoticeKind::Success, "已重新连接");
                } else if self.initial_version_warning
                    && let Some(server) = &self.server_version
                    && let Some(message) = server.toast()
                {
                    self.notify(super::NoticeKind::Warning, message);
                }
                self.initial_version_warning = false;
                self.back.clear();
                self.refresh_files();
                self.outgoing.push(Request::Quota);
                if self.page == Page::Shares {
                    self.start_share(Vec::new(), super::share::Mode::Sent);
                }
                if self.page == Page::Trash {
                    self.refresh_trash();
                }
            }
            Account::Ready => {
                if files_changed {
                    let paths = if previous.checked_add(1) == Some(self.totals.files_changed) {
                        self.totals.changed_paths.as_slice()
                    } else {
                        &[]
                    };
                    for listing in &mut self.back {
                        listing.stale |= affected(&listing.query, paths);
                    }
                    if affected(&self.files.query, paths) {
                        self.files_due = true;
                        self.files.stale = true;
                    }
                }
                self.quota_due |= files_changed || trash_changed;
                self.trash_due |=
                    trash_changed && (self.trash.page > 0 || self.trash.pending.is_some());
                self.trash.stale |= self.trash_due;
                self.flush_refresh(std::time::Instant::now());
            }
            Account::Missing if first => self.open_login(),
            Account::Expired => {
                if was_ready {
                    self.dialogs.clear();
                    self.back.clear();
                    self.files.clear_selection();
                    self.trash.checked.clear();
                    self.reset_submission();
                }
                self.message = "登录已失效，请重新登录".into();
            }
            Account::Invalid(message)
                if message == crate::protocol::INVALID_DEFAULT_CONFIG
                    || self.account.records_unavailable() =>
            {
                self.message.clear();
            }
            Account::Invalid(message) if message != crate::protocol::VERIFYING_ACCOUNT => {
                self.message.clone_from(message)
            }
            _ => {}
        }
    }

    pub(in crate::tui) fn disconnected(&mut self, message: &str) {
        self.share_kinds.clear();
        self.share_unconfirmed |= self
            .share
            .take()
            .and_then(|p| p.pending)
            .is_some_and(|(_, action)| action.writes());
        self.clipboard = None;
        self.outgoing
            .retain(|r| !matches!(r, Request::Share { .. } | Request::PrepareShare { .. }));
        self.connected = false;
        self.server_version = None;
        self.sorting = None;
        self.pending_tasks = None;
        self.nav = false;
        self.tools = None;
        self.notice = None;
        self.rates = Default::default();
        self.dialogs.clear();
        self.reset_submission();
        self.files.pending = None;
        self.trash.pending = None;
        self.message = message.to_string();
    }

    pub(in crate::tui) fn send_failed(&mut self, request: Request) {
        match request {
            Request::Share { id, .. } => {
                return self.share_reply(
                    id,
                    crate::protocol::share::Reply::Error {
                        code: "failed".into(),
                        message: "请求未送达，请核对后重试".into(),
                    },
                );
            }
            Request::Browse {
                view, local_filter, ..
            } => {
                self.receive(Event::PageError {
                    view: local_filter.map_or(view, |filter| filter.view),
                    message: "请求暂未发送，请重试".into(),
                });
                return;
            }
            Request::Prepare(_)
            | Request::PrepareShare { .. }
            | Request::PrepareRuleEdit { .. }
            | Request::PrepareConflict { .. }
            | Request::PreviewPage { .. } => {
                return self.receive(Event::Error("请求暂未发送，请重试".into()));
            }
            Request::CancelPrepare => {
                // 取消未送达，原预览仍在运行，不能把它的响应交给下一次检查。
                self.outgoing.push(Request::CancelPrepare);
            }
            Request::Tasks(query) => {
                if self.pending_tasks.as_ref() != Some(&query) {
                    return;
                }
                self.pending_tasks = None;
                let previous = self.totals.query.clone();
                self.filter = previous.filter;
                self.rule_scope = previous.rule;
            }
            Request::Write { id, .. } => {
                return self.receipt(&id, false, "请求暂未发送，请重试".into());
            }
            Request::BackgroundPage(Some((job, offset))) => {
                if matches!(self.dialogs.last(), Some(Dialog::Background(view))
                    if view.detail.as_ref() == Some(&job) && view.offset == offset)
                {
                    self.dialog_error = Some("详情请求未发送，请返回后重新打开".into());
                }
                return;
            }
            Request::Login { id, .. } | Request::SaveLogin(id) => {
                self.outgoing.push(Request::LoginCancel);
                return self.login_update(
                    id,
                    crate::protocol::LoginStatus::Failed("请求暂未发送，请重试".into()),
                );
            }
            Request::LoginCancel => {
                self.outgoing.push(Request::LoginCancel);
                return;
            }
            _ => {}
        }
        if self.ready() && self.dialogs.is_empty() {
            self.notify(super::NoticeKind::Error, "请求暂未发送，请重试");
        } else {
            self.message = "请求暂未发送，请重试".into();
        }
    }

    pub(super) fn find_view(&mut self, id: u64) -> Option<&mut Listing> {
        if self.files.id == id {
            return Some(&mut self.files);
        }
        if self.trash.id == id {
            return Some(&mut self.trash);
        }
        self.dialogs.iter_mut().find_map(|dialog| match dialog {
            Dialog::Picker(picker) => {
                if picker.listing.id == id {
                    Some(&mut picker.listing)
                } else {
                    picker.filter.local.as_mut().filter(|list| list.id == id)
                }
            }
            _ => None,
        })
    }

    pub(super) fn next_id(&mut self) -> u64 {
        let id = self.next_view;
        self.next_view += 1;
        id
    }

    pub(super) fn browse(&mut self, view: u64, page: u32) {
        let mut folders_only = false;
        let mut local_filter = None;
        let mut source = view;
        for dialog in &self.dialogs {
            if let Dialog::Picker(p) = dialog {
                if p.filter.local.as_ref().is_some_and(|list| list.id == view) {
                    local_filter = Some(crate::protocol::LocalFilter {
                        view,
                        keyword: p.filter.text.clone(),
                    });
                    source = p.listing.id;
                }
                if p.listing.id == source {
                    folders_only = !p.is_source();
                    break;
                }
            }
        }
        let order = if view == self.files.id && matches!(self.files.query, View::Directory(_)) {
            self.order
        } else {
            Default::default()
        };
        if self.ready()
            && let Some(listing) = self.find_view(view)
            && listing.pending.is_none()
        {
            if listing.page == 0 {
                listing.order = order;
            }
            listing.pending = Some(page);
            listing.error = None;
            let query = listing.query.clone();
            let directory_id = listing.directory_id.clone();
            self.outgoing.push(Request::Browse {
                folders_only,
                local_filter,
                view: source,
                query,
                page,
                directory_id,
                order,
            });
        }
    }

    fn current_view(&self, id: u64) -> bool {
        matches!(self.page, Page::Files) && self.files.id == id
            || matches!(self.page, Page::Trash) && self.trash.id == id
    }

    pub(super) fn retry_refresh(&mut self) {
        let list = if self.page == Page::Trash {
            &mut self.trash
        } else {
            &mut self.files
        };
        list.manual_refresh();
        self.notice = None;
        let view = list.id;
        self.browse(view, 1);
    }

    pub(super) fn manual_refresh(&mut self) {
        let listing = match self.page {
            Page::Files => {
                self.refresh_files();
                self.outgoing.push(Request::Quota);
                &mut self.files
            }
            Page::Trash => {
                self.refresh_trash();
                &mut self.trash
            }
            _ => return,
        };
        listing.manual_refresh();
        self.notice = None;
    }

    pub(super) fn refresh_files(&mut self) {
        self.files_due = false;
        if let Some((view, _)) = self.sorting {
            self.finish_sort(view, Some("目录已刷新，请重试"));
        }
        let id = self.next_id();
        self.files.restart(id, self.has_parent());
        self.browse(id, 1);
    }

    pub(super) fn refresh_trash(&mut self) {
        self.trash_due = false;
        let id = self.next_id();
        self.trash.restart(id, false);
        self.browse(id, 1);
    }
}
