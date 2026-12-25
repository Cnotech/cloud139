use super::{Account, App, Dialog, Draft, Listing, Page, Request, Row, State, View};
use crate::protocol::{Event, PLAN_PAGE, Write};
use qrcode::{Color, QrCode};

impl App {
    pub(in crate::tui) fn receive(&mut self, event: Event) {
        if self.download_response(&event) {
            return;
        }
        match event {
            Event::Heartbeat => {}
            Event::Connected { peer, local } => {
                self.peer = peer;
                self.local = local;
                self.message = "正在读取服务状态…".into();
            }
            Event::Disconnected(message) => self.disconnected(&message),
            Event::Fatal(message) => {
                self.disconnected(&message);
                self.fatal = Some(message);
            }
            Event::Snapshot {
                epoch,
                account,
                state,
            } => self.snapshot(epoch, account, state),
            Event::Quota { used, total } => self.quota = Some((used, total)),
            Event::Login { url, message } => {
                self.login_running = url.is_some();
                self.qr = url.and_then(|value| match qr_lines(&value) {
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
                listing.updated = Some(chrono::Utc::now());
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
                        self.message = "目标在后续页，继续加载以查找此项目".into();
                    } else {
                        self.message = "目录中未确认该搜索结果，请刷新搜索".into();
                    }
                }
            }
            Event::PrepareCancelled => self.preparing = None,
            Event::PageError { view, message } => {
                if let Some(listing) = self.find_view(view) {
                    listing.pending = None;
                    listing.error = Some(message.clone());
                    self.message = message;
                }
            }
            Event::PreviewPage {
                plan: id,
                offset,
                rows,
            } => {
                if let Some(Dialog::Review {
                    plan,
                    cursor,
                    button,
                    ..
                }) = self
                    .dialogs
                    .iter_mut()
                    .rev()
                    .find(|d| matches!(d, Dialog::Review { .. }))
                    && plan.id == id
                    && offset.is_multiple_of(PLAN_PAGE)
                    && offset < plan.metrics.len()
                    && rows.len() == PLAN_PAGE.min(plan.metrics.len() - offset)
                {
                    plan.rows = rows;
                    plan.offset = offset;
                    *cursor = Default::default();
                    *button = 0;
                }
            }
            Event::Preview(plan) => {
                if self
                    .preparing
                    .as_ref()
                    .is_some_and(|preview| preview.abandoned)
                {
                    self.outgoing.push(Request::Discard(plan.id));
                    return;
                }
                match self.preparing.take() {
                    Some(preview) if self.ready() => {
                        if plan.offset != 0
                            || (!plan.metrics.is_empty()
                                && plan.rows.len() != plan.metrics.len().min(PLAN_PAGE))
                        {
                            self.outgoing.push(Request::Discard(plan.id));
                            self.message = "预览范围不完整，请重新生成".into();
                            return;
                        }
                        let decisions = if plan.metrics.is_empty() {
                            plan.rows.iter().map(|row| row.decision.clone()).collect()
                        } else {
                            plan.metrics.iter().map(|m| m.decision.clone()).collect()
                        };
                        self.dialogs.push(Dialog::Review {
                            draft: preview.draft,
                            plan,
                            retargetable: preview.retargetable,
                            decisions,
                            summary: None,
                            cursor: Default::default(),
                            button: 0,
                        });
                        self.message = "已生成预览，请核对范围".into();
                    }
                    _ => self.outgoing.push(Request::Discard(plan.id)),
                }
            }
            Event::Receipt { message, .. } => self.message = message,
            Event::Error(message) => {
                if self
                    .preparing
                    .as_ref()
                    .is_some_and(|preview| !preview.abandoned)
                {
                    self.preparing = None;
                }
                self.message = message;
            }
        }
    }

    pub(super) fn snapshot(&mut self, epoch: u64, account: Account, state: State) {
        let was_connected = self.connected;
        let epoch_changed = self.epoch != Some(epoch);
        let was_ready = self.account == Account::Ready;
        let first = !was_connected || epoch_changed || self.account != account;
        if !first && self.account == account && state.revision < self.revision {
            return;
        }
        if epoch_changed || !was_connected {
            self.filter = super::Filter::All;
            self.transfer = Default::default();
            self.dialogs.clear();
            self.back.clear();
            self.preparing = None;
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
        self.connected = true;
        self.epoch = Some(epoch);
        self.account = account;
        let old_task = self
            .filtered_tasks()
            .nth(self.transfer.index)
            .map(|task| task.id.clone());
        let old_rule = self.rules.get(self.sync.index).map(|rule| rule.id.clone());
        // 完成通知独立于当前筛选和页码。翻历史页不会触发云端刷新。
        let files_changed = state.totals.files_changed != self.totals.files_changed;
        let trash_changed = state.totals.trash_changed != self.totals.trash_changed;
        self.totals = state.totals;
        self.revision = state.revision;
        self.limit = state.limit;
        self.rates.update(&state.tasks, std::time::Instant::now());
        self.tasks = state.tasks;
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
                    self.preparing = None;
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
        self.rates = Default::default();
        self.login_running = false;
        self.dialogs.clear();
        self.preparing = None;
        self.qr = None;
        self.files.pending = None;
        self.trash.pending = None;
        self.message = message.to_string();
    }

    pub(in crate::tui) fn send_failed(&mut self, request: Request) {
        match request {
            Request::Browse { view, .. } => self.receive(Event::PageError {
                view,
                message: "请求暂未发送，请重试".into(),
            }),
            Request::Prepare(_) | Request::PrepareConflict { .. } | Request::CancelPrepare => {
                self.preparing = None
            }
            Request::LoginStart => self.login_running = false,
            _ => {}
        }
        self.message = "请求暂未发送，请重试".into();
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
            self.outgoing.push(Request::Browse { view, query, page });
        }
    }

    pub(super) fn refresh_files(&mut self) {
        let id = self.next_id();
        let mut listing = Listing::new(id, self.files.query.clone());
        listing.anchor = match self.files.row(self.files.cursor.index, self.has_parent()) {
            Some(Row::Entry(item)) if !item.id.is_empty() => Some(item.id.clone()),
            _ => self.files.anchor.clone(),
        };
        listing.restoring = self
            .files
            .checked
            .union(&self.files.restoring)
            .cloned()
            .collect();
        listing.updated = self.files.updated;
        listing.stale = self.files.page > 0 || self.files.stale;
        listing.items = std::mem::take(&mut self.files.items);
        listing.checked = std::mem::take(&mut self.files.checked);
        listing.cursor = self.files.cursor.clone();
        self.files = listing;
        self.browse(id, 1);
    }

    pub(super) fn refresh_trash(&mut self) {
        let id = self.next_id();
        let mut listing = Listing::new(id, View::Trash);
        listing.anchor = self.trash.focused(false).map(|item| item.id.clone());
        listing.restoring = self
            .trash
            .checked
            .union(&self.trash.restoring)
            .cloned()
            .collect();
        listing.updated = self.trash.updated;
        listing.stale = self.trash.page > 0 || self.trash.stale;
        listing.items = std::mem::take(&mut self.trash.items);
        listing.checked = std::mem::take(&mut self.trash.checked);
        listing.cursor = self.trash.cursor.clone();
        self.trash = listing;
        self.browse(id, 1);
    }

    pub(super) fn prepare(&mut self, draft: Draft) {
        if !self.ready() || self.preparing.is_some() {
            self.message = "当前无法预览，请等待连接或上一项预览".into();
            return;
        }
        self.preparing = Some(super::PendingPreview {
            draft: draft.clone(),
            abandoned: false,
            retargetable: true,
        });
        self.message = "正在生成预览…".into();
        self.outgoing.push(Request::Prepare(draft));
    }

    pub(super) fn prepare_conflict(&mut self, task: super::Task) {
        if !self.ready() || self.preparing.is_some() {
            self.message = "正在等待连接或上一项预览".into();
            return;
        }
        self.preparing = Some(super::PendingPreview {
            draft: Draft {
                op: task.op,
                sources: Vec::new(),
                target: task.target,
            },
            abandoned: false,
            retargetable: false,
        });
        self.message = "正在核实两端的版本…".into();
        self.outgoing
            .push(Request::PrepareConflict { task: task.id });
    }

    pub(super) fn write(&mut self, write: Write) {
        if !self.ready() {
            self.message = "连接不可用，无法提交".into();
            return;
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.message = "等待服务确认…".into();
        self.outgoing.push(Request::Write { id, write });
    }
}

fn qr_lines(value: &str) -> Result<Vec<String>, qrcode::types::QrError> {
    let code = QrCode::new(value.as_bytes())?;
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
