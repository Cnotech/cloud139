use super::{Account, App, Dialog, Listing, Page, Request, State, View};
use crate::protocol::{Event, PLAN_PAGE};
use qrcode::{Color, QrCode};

impl App {
    pub(in crate::tui) fn receive(&mut self, event: Event) {
        match event {
            Event::ServerStopping => self.quit = Some(super::Quit::Client),
            Event::Heartbeat => {}
            Event::Connected {
                peer,
                server_version,
                config_path,
                home_dir,
                local,
                direct_rename,
            } => {
                self.peer = peer;
                self.server_version =
                    crate::tui::version::ServerVersion::new(server_version.as_deref());
                self.config_path = config_path;
                self.local = local;
                self.default_download = if local {
                    self.initial_local()
                } else {
                    home_dir.unwrap_or_default()
                };
                self.direct_rename = direct_rename;
                if self.epoch.is_none() {
                    self.message = "正在读取服务状态…".into();
                }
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
            Event::Quota { used, total } => self.quota = Some((used, total)),
            Event::Relogin { id, status } => self.relogin_update(id, status),
            Event::Login { url, message } => {
                self.login_running = url.is_some();
                self.qr = url.and_then(|value| match qr_lines(&value, qrcode::EcLevel::M) {
                    Ok(lines) => Some(lines),
                    Err(error) => {
                        self.message = format!("无法显示二维码：{error}");
                        None
                    }
                });
                self.login_message = message;
            }
            Event::Page {
                view,
                path,
                page,
                mut items,
                more,
                total,
            } => {
                let files_parent = self.has_parent();
                let files_id = self.files.id;
                let picker = self.dialogs.iter().find_map(|dialog| match dialog {
                    Dialog::Picker(picker) if picker.listing.id == view => Some(picker.is_source()),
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
                    listing.stale = false;
                }
                let manual = listing.refresh.take().is_some();
                listing.path = path;
                listing.pending = None;
                listing.error = None;
                listing.more = more;
                listing.page = page;
                listing.total = total;
                let extra = usize::from(parent);
                if page > 1 && !items.is_empty() {
                    listing.cursor.index = listing.items.len() + extra;
                }
                if picker == Some(false) {
                    items.retain(|item| item.dir);
                }
                if page == 1 && picker.is_some() && !items.is_empty() {
                    listing.cursor.index = extra;
                }
                listing.items.append(&mut items);
                for (index, item) in listing.items.iter().enumerate() {
                    if listing.restoring.remove(&item.id) {
                        listing.checked.insert(item.id.clone());
                    }
                    if listing.anchor.as_ref().is_some_and(|anchor| {
                        anchor == &item.id
                            || anchor.strip_prefix("path:") == Some(item.path.as_str())
                    }) {
                        listing.cursor.index = index + extra;
                        listing.anchor = None;
                    }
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
            Event::PrepareCancelled => self.cancelling = false,
            Event::PageError { view, message } => {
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
                    plan.rows = rows;
                    plan.offset = offset;
                    *cursor = Default::default();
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
                // 早期协议 v2 的拒绝回执只有固定前缀。
                let accepted = accepted.unwrap_or_else(|| !message.starts_with("没有提交，"));
                self.receipt(&id, accepted, message);
                if accepted && let Some(record) = background {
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
            self.pending_tasks = None;
        } else if let Some(query) = &self.pending_tasks {
            if state.totals.page != query.page
                || state.totals.query.as_ref().is_some_and(|q| q != query)
            {
                return;
            }
            self.pending_tasks = None;
            self.tasks.clear();
            self.transfer = Default::default();
        }
        let saved = matches!(self.dialogs.last(), Some(Dialog::Relogin(login)) if login.committing && login.pending.is_none());
        if epoch_changed || !was_connected {
            self.filter = super::Filter::All;
            self.transfer = Default::default();
            if !saved
                || !matches!(&account, Account::Invalid(reason) if reason == crate::protocol::VERIFYING_ACCOUNT)
            {
                self.dialogs.clear();
            }
            self.reset_submission();
            self.back.clear();
            self.quota = None;
            self.transfer_scope = None;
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
        // 旧服务的快照可能仍包含永久删除记录。
        self.tasks
            .retain(|task| task.op != crate::protocol::Operation::Purge);
        self.refresh_completed_detail();
        // 只调整当前页显示顺序，同组保留服务端优先级，焦点仍按任务标识恢复。
        self.tasks.sort_by_key(|task| {
            use super::Status::*;
            match task.status {
                Running => 0,
                Waiting => 1,
                Paused => 2,
                Unknown => 3,
                Failed => 4,
                Skipped => 5,
                Done => 6,
                Cancelled => 7,
            }
        });
        self.rules = state.rules;
        self.rules.sort_by_key(|rule| rule.paused);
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
        match &self.account {
            Account::Ready if first => {
                self.login_running = false;
                self.qr = None;
                self.message.clear();
                if saved {
                    self.notify(super::NoticeKind::Success, "已重新登录");
                } else if restored {
                    self.notify(super::NoticeKind::Success, "已重新连接");
                } else if self.initial_version_check
                    && let Some(message) = self.server_version.toast()
                {
                    self.notify(super::NoticeKind::Warning, message);
                }
                self.initial_version_check = false;
                self.back.clear();
                self.refresh_files();
                self.outgoing.push(Request::Quota);
                if self.page == Page::Trash {
                    self.refresh_trash();
                }
            }
            Account::Ready => {
                if files_changed {
                    // 返回先前的目录时重新读取，但保留已加载条目和光标。
                    for listing in &mut self.back {
                        listing.stale = true;
                    }
                    self.refresh_files();
                    self.outgoing.push(Request::Quota);
                }
                if trash_changed && !files_changed {
                    self.outgoing.push(Request::Quota);
                }
                if trash_changed && self.trash.page > 0 {
                    self.refresh_trash();
                }
            }
            Account::Missing if first => self.start_login(),
            Account::Expired => {
                if was_ready {
                    self.dialogs.clear();
                    self.back.clear();
                    self.files.checked.clear();
                    self.trash.checked.clear();
                    self.reset_submission();
                    self.qr = None;
                }
                self.message = "登录已失效，请重新扫码".into();
            }
            Account::Invalid(message) => self.message.clone_from(message),
            _ => {}
        }
    }

    pub(in crate::tui) fn disconnected(&mut self, message: &str) {
        self.connected = false;
        self.pending_tasks = None;
        self.nav = false;
        self.tools = None;
        self.notice = None;
        self.rates = Default::default();
        self.login_running = false;
        self.dialogs.clear();
        self.reset_submission();
        self.qr = None;
        self.files.pending = None;
        self.trash.pending = None;
        self.message = message.to_string();
    }

    pub(in crate::tui) fn send_failed(&mut self, request: Request) {
        match request {
            Request::Browse { view, .. } => {
                self.receive(Event::PageError {
                    view,
                    message: "请求暂未发送，请重试".into(),
                });
                return;
            }
            Request::Prepare(_) | Request::PrepareConflict { .. } | Request::PreviewPage { .. } => {
                return self.check_failed("请求暂未发送，请重试".into());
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
                let previous = self.totals.query.clone().unwrap_or_default();
                self.filter = previous.filter;
                self.transfer_scope = previous.job;
                self.rule_scope = previous.rule;
            }
            Request::Write { id, .. } => {
                return self.receipt(&id, false, "请求暂未发送，请重试".into());
            }
            Request::BackgroundPage(Some(_)) => {
                self.dialog_error = Some("详情请求未发送，请返回后重新打开".into());
                return;
            }
            Request::LoginStart => self.login_running = false,
            Request::Relogin { id, .. } | Request::SaveLogin(id) => {
                self.outgoing.push(Request::LoginCancel);
                return self.relogin_update(
                    id,
                    crate::protocol::ReloginStatus::Failed("请求暂未发送，请重试".into()),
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
            Dialog::Picker(picker) if picker.listing.id == id => Some(&mut picker.listing),
            _ => None,
        })
    }

    pub(super) fn start_login(&mut self) {
        if !self.connected || matches!(self.account, Account::Invalid(_) | Account::Ready) {
            return;
        }
        self.qr = None;
        self.login_running = true;
        self.login_message = "正在获取二维码…".into();
        self.outgoing.push(Request::LoginStart);
    }

    pub(super) fn cancel_login(&mut self) {
        if self.login_running {
            self.qr = None;
            self.login_running = false;
            self.login_message = "已取消扫码，按 r 重试".into();
            self.outgoing.push(Request::LoginCancel);
        }
    }

    pub(super) fn next_id(&mut self) -> u64 {
        let id = self.next_view;
        self.next_view += 1;
        id
    }

    pub(super) fn browse(&mut self, view: u64, page: u32) {
        if self.ready()
            && let Some(listing) = self.find_view(view)
            && listing.pending.is_none()
        {
            listing.pending = Some(page);
            listing.error = None;
            let query = listing.query.clone();
            let directory_id = listing.directory_id.clone();
            self.outgoing.push(Request::Browse {
                view,
                query,
                page,
                directory_id,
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
        let id = self.next_id();
        self.files.restart(id, self.has_parent());
        self.browse(id, 1);
    }

    pub(super) fn refresh_trash(&mut self) {
        let id = self.next_id();
        self.trash.restart(id, false);
        self.browse(id, 1);
    }
}

pub(super) fn qr_lines(
    value: &str,
    level: qrcode::EcLevel,
) -> Result<Vec<String>, qrcode::types::QrError> {
    let code = QrCode::with_error_correction_level(value.as_bytes(), level)?;
    let width = code.width();
    let pixels = code.to_colors();
    let extent = width + 8;
    let dark = |x: usize, y: usize| {
        x >= 4
            && y >= 4
            && x - 4 < width
            && y - 4 < width
            && pixels[(y - 4) * width + x - 4] == Color::Dark
    };
    Ok((0..extent)
        .step_by(2)
        .map(|y| {
            (0..extent)
                .map(|x| match (dark(x, y), dark(x, y + 1)) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                })
                .collect()
        })
        .collect())
}
