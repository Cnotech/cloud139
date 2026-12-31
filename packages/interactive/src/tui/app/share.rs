//! 分享弹窗只属于当前终端。请求号同时隔离切换视图后的迟到响应。
use super::{App, Hit, Item, NoticeKind, Request};
use crate::protocol::share::{Action, Detail, Record, Reply, Source};
use cloud139::share::CancelStatus;
use crossterm::event::{
    Event, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::Position;
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub(in crate::tui) enum Kind {
    Folder,
    Multiple,
}

impl Record {
    pub(in crate::tui) fn status_at(&self, now: i64) -> cloud139::share::Status {
        use cloud139::share::Status;
        if self.status != Status::Invalid && self.expires_at.is_some_and(|end| end <= now) {
            Status::Expired
        } else {
            self.status
        }
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(in crate::tui) enum Mode {
    Settings,
    #[default]
    Sent,
    Detail,
    Cancel,
    Input,
    Code,
    Folder,
    File,
    Report,
}
#[derive(Default)]
pub(in crate::tui) struct Directory {
    pub path: String,
    pub title: String,
    pub nodes: Vec<Item>,
    pub permanent: Option<bool>,
    pub expires_at: Option<i64>,
    pub checked: HashSet<usize>,
    pub all_pending: bool,
    pub top: usize,
    pub visible: usize,
    pub index: usize,
    pub total: Option<usize>,
}
#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(in crate::tui) enum Setting {
    #[default]
    Expiry,
    NoCode,
}

pub(in crate::tui) const CREATE_BUTTONS: [(K, &str, &str); 2] =
    [(K::Esc, "Esc", "取消"), (K::F(9), "F9", "创建链接")];

#[derive(Default)]
pub(in crate::tui) struct Panel {
    pub mode: Mode,
    pub sources: Vec<Item>,
    pub setting: Setting,
    pub path_height: usize,
    pub expiry: usize,
    pub no_code: bool,
    pub records: Vec<Record>,
    pub selected: HashSet<String>,
    pub cancel: Vec<Record>,
    pub total: usize,
    pub detail: Option<Detail>,
    // 只有从发出列表打开的详情可以删除，按打开时的 ID 限定范围。
    detail_id: Option<String>,
    pub input: String,
    pub code: String,
    pub folder: Directory,
    pub saving: HashSet<String>,
    history: Vec<Directory>,
    // 列表读取与链接输入各有独立回执，慢速首屏不应拦截打开链接。
    pub loading: Option<(u64, usize)>,
    pub list_status: String,
    pub pending: Option<(u64, Action)>,
    pub status: String,
    pub copy_notice: Option<super::Notice>,
    pub sent: super::Cursor,
    pub focus: Option<usize>,
    pub report: Vec<String>,
    pub scroll: usize,
    pub text_rows: usize,
}
type Button = (K, &'static str, &'static str);
impl Panel {
    pub fn modal(&self) -> bool {
        self.mode != Mode::Sent
    }

    pub fn browsing(&self) -> bool {
        matches!(self.mode, Mode::File | Mode::Folder)
    }
    fn selected_nodes(&self) -> Vec<Item> {
        if self.mode == Mode::File || self.folder.checked.is_empty() {
            self.folder
                .nodes
                .get(self.folder.index)
                .cloned()
                .into_iter()
                .collect()
        } else {
            self.folder
                .nodes
                .iter()
                .enumerate()
                .filter(|(i, _)| self.folder.checked.contains(i))
                .map(|(_, v)| v.clone())
                .collect()
        }
    }
    fn select_all(&mut self) -> Option<Action> {
        let n = self.folder.nodes.len();
        if self.folder.total != Some(n) {
            self.folder.all_pending = true;
            return Some(self.visit(self.folder.path.clone(), n / 100 + 1));
        }
        self.folder.all_pending = false;
        if self.folder.checked.len() == n {
            self.folder.checked.clear()
        } else {
            self.folder.checked = (0..n).collect()
        }
        None
    }
    pub fn days(&self) -> Option<u8> {
        [None, Some(7), Some(1)][self.expiry]
    }
    pub fn editing(&self) -> bool {
        matches!(self.mode, Mode::Input | Mode::Code)
    }
    // 到期时移除敏感信息，同时撤销按钮焦点，防止复制位置变成删除。
    pub(in crate::tui) fn expire_detail(&mut self, now: i64) {
        use cloud139::share::Status;
        let Some(d) = &mut self.detail else { return };
        let unavailable = match &d.source {
            Source::Sent { record, .. } => {
                matches!(record.status_at(now), Status::Invalid | Status::Expired)
            }
            Source::Created { expires_at, .. } => expires_at.is_some_and(|t| t <= now),
        };
        if unavailable && (d.url.is_some() || d.code.is_some()) {
            d.url = None;
            d.code = None;
            if self.mode == Mode::Detail {
                self.focus = None;
                self.copy_notice = None;
                self.status.clear();
            }
        }
    }

    pub fn buttons(&self) -> Vec<Button> {
        use K::*;
        if let Some((_, action)) = &self.pending {
            return if action.writes() {
                vec![]
            } else {
                vec![(Esc, "Esc", "取消")]
            };
        }
        match self.mode {
            Mode::Input => vec![(Esc, "Esc", "取消"), (F(9), "F9", "打开")],
            Mode::Code => vec![(Esc, "Esc", "上一步"), (F(9), "F9", "提取并打开")],
            Mode::Settings => CREATE_BUTTONS.to_vec(),
            Mode::Cancel => vec![(Esc, "Esc", "取消"), (Char('y'), "y", "确认删除")],
            Mode::Sent => vec![],
            Mode::Detail => {
                let mut b = vec![(Esc, "Esc", "关闭")];
                if let Some(d) = &self.detail
                    && d.url.is_some()
                {
                    b.push((
                        Char('c'),
                        "c",
                        if d.code.is_some() {
                            "复制链接及提取码"
                        } else {
                            "复制链接"
                        },
                    ));
                }
                if self.detail_id.is_some() {
                    b.push((Delete, "Del", "删除分享"));
                }
                b
            }
            Mode::Folder => {
                let mut b = vec![(Esc, "Esc", "关闭")];
                if !self.history.is_empty() {
                    b.push((Backspace, "退格", "上一级"))
                }
                if let Some(row) = self.folder.nodes.get(self.folder.index) {
                    b.push((Enter, "Enter", if row.dir { "进入" } else { "详情" }));
                    b.push((Char('d'), "d", "下载"));
                    b.push((Char('s'), "s", "转存"));
                }
                b
            }
            Mode::File => vec![
                (Esc, "Esc", "返回"),
                (Char('d'), "d", "下载"),
                (Char('s'), "s", "转存"),
            ],
            Mode::Report => vec![(Esc, "Esc", "关闭")],
        }
    }
    fn scroll_paths(&mut self, delta: isize) {
        self.scroll = self
            .scroll
            .saturating_add_signed(delta)
            .min(self.text_rows.saturating_sub(self.path_height));
    }

    fn settings_key(&mut self, key: K) -> K {
        use K::*;
        if super::input::move_focus(
            &mut self.focus,
            CREATE_BUTTONS.len(),
            KeyEvent::new(key, KeyModifiers::NONE),
        ) {
            return Null;
        }
        match key {
            Up => self.setting = Setting::Expiry,
            Down => self.setting = Setting::NoCode,
            Left | Right if self.setting == Setting::Expiry => {
                self.expiry = (self.expiry + if key == Left { 2 } else { 1 }) % 3;
            }
            Enter => {
                if let Some(i) = self.focus {
                    return CREATE_BUTTONS[i].0;
                }
                if self.setting == Setting::NoCode {
                    self.no_code = !self.no_code;
                }
            }
            Char('t') => {
                self.focus = None;
                self.setting = Setting::NoCode;
                self.no_code = !self.no_code;
            }
            Home => self.scroll = 0,
            End => self.scroll_paths(isize::MAX),
            PageUp => self.scroll_paths(-(self.path_height as isize)),
            PageDown => self.scroll_paths(self.path_height as isize),
            Esc | F(9) => return key,
            _ => {}
        }
        Null
    }

    fn visit(&self, path: String, page: usize) -> Action {
        Action::Open {
            input: self.input.clone(),
            code: (!self.code.is_empty()).then(|| self.code.clone()),
            path,
            page,
        }
    }
    fn back_from_cancel(&mut self) {
        self.cancel.clear();
        self.scroll = 0;
        self.mode = if self.detail_id.is_some() {
            Mode::Detail
        } else {
            Mode::Sent
        };
    }
    fn count(&self) -> usize {
        match self.mode {
            Mode::Sent => self.records.len(),
            Mode::Folder => self.folder.nodes.len(),
            _ => self.text_rows,
        }
    }
    pub fn cursor(&self) -> usize {
        match self.mode {
            Mode::Sent => self.sent.index,
            Mode::Folder => self.folder.index,
            _ => self.scroll,
        }
    }
    fn move_to(&mut self, i: usize) -> Option<Action> {
        let n = self.count();
        let i = i.min(n.saturating_sub(1));
        self.focus = None;
        match self.mode {
            Mode::Sent => {
                self.sent.index = i;
                if n < self.total && i + 3 >= n {
                    return Some(Action::List(n / 100 + 1));
                }
            }
            Mode::Folder => {
                self.folder.index = i;
                if self.folder.total.is_none_or(|t| n < t) && i + 3 >= n {
                    return Some(self.visit(self.folder.path.clone(), n / 100 + 1));
                }
            }
            _ => self.scroll = i,
        }
        None
    }
    fn paste(&mut self, s: &str) {
        self.focus = None;
        self.status.clear();
        let value = match self.mode {
            Mode::Input => &mut self.input,
            Mode::Code => &mut self.code,
            _ => return,
        };
        if value.len() + s.len() <= 16384 {
            value.extend(s.chars().map(|c| if c.is_control() { ' ' } else { c }));
        }
    }
    fn edit(&mut self, key: K) -> Option<Action> {
        let field = if self.mode == Mode::Code {
            &mut self.code
        } else {
            &mut self.input
        };
        match key {
            K::Char(c) => self.paste(&c.to_string()),
            K::Backspace => {
                self.focus = None;
                self.status.clear();
                field.pop();
            }
            K::F(9) | K::Enter => {
                let code = (self.mode == Mode::Code).then_some(self.code.as_str());
                match cloud139::share::ShareLink::parse(&self.input, code) {
                    Ok(_) => return Some(self.visit("/".into(), 1)),
                    Err(e) => self.status = e.to_string(),
                }
            }
            _ => {}
        }
        None
    }
    pub fn sent_status(&self) -> &str {
        if !self.modal() && !self.status.is_empty() {
            &self.status
        } else {
            &self.list_status
        }
    }

    fn list_reply(&mut self, page: usize, reply: Reply) {
        self.list_status.clear();
        match reply {
            Reply::List { records, total } => {
                if page == 1 {
                    if let Some(current) = self.records.get(self.sent.index)
                        && let Some(index) = records.iter().position(|r| r.id == current.id)
                    {
                        self.sent.index = index;
                    }
                    self.cancel.clear();
                    self.records.clear();
                    self.selected.clear();
                } else if total != self.total
                    || records
                        .iter()
                        .any(|r| self.records.iter().any(|old| old.id == r.id))
                {
                    self.list_status = "列表有变化，请按 F5 刷新".into();
                    return;
                }
                self.total = total;
                self.records.extend(records);
                self.sent.index = self.sent.index.min(self.records.len().saturating_sub(1));
            }
            Reply::Error { message, .. } => self.list_status = message,
            _ => self.list_status = "分享列表响应异常，请按 F5 刷新".into(),
        }
    }

    fn respond(&mut self, action: Action, reply: Reply) {
        self.status.clear();
        let focus = self.focus.take();
        match reply {
            Reply::Checked(_) => self.status = "分享响应异常".into(),
            Reply::Detail(mut d) => {
                if d.no_code == Some(true) {
                    d.code = None;
                }
                self.detail_id = match action {
                    Action::Detail(id) => Some(id),
                    _ => None,
                };
                self.detail = Some(d);
                self.scroll = 0;
                self.mode = Mode::Detail;
            }
            Reply::List { .. } => self.status = "分享响应异常".into(),
            Reply::Folder {
                items,
                permanent,
                expires_at,
                title,
                total,
            } => {
                let Action::Open { path, page, .. } = action else {
                    return;
                };
                let mut ids = HashSet::new();
                let mut paths = HashSet::new();
                let prior = if page == 1 {
                    &[][..]
                } else {
                    &self.folder.nodes[..]
                };
                let count = prior.len() + items.len();
                if total.is_some_and(|n| n < count)
                    || (total != Some(count) && items.len() != 100)
                    || (page > 1
                        && (path != self.folder.path
                            || (page - 1) * 100 != prior.len()
                            || self.folder.total.is_some() && total != self.folder.total))
                    || prior
                        .iter()
                        .chain(&items)
                        .any(|v| !ids.insert(&v.id) || !paths.insert(&v.path))
                {
                    self.status = "分享内容有变化或重名，请重新打开核对".into();
                    return;
                }
                if page == 1 {
                    if self.mode == Mode::Folder {
                        self.history.push(std::mem::take(&mut self.folder))
                    }
                    self.folder = Directory {
                        path,
                        permanent,
                        expires_at,
                        title,
                        ..Default::default()
                    };
                }
                self.mode = Mode::Folder;
                self.folder.nodes.extend(items);
                self.folder.total = total;
            }
            Reply::Cancelled(results) => {
                self.detail = None;
                self.detail_id = None;
                self.selected.clear();
                self.report = results
                    .into_iter()
                    .map(|(id, status)| {
                        format!(
                            "{}  {}  {}",
                            match status {
                                CancelStatus::Cancelled => "已取消",
                                CancelStatus::Failed => "取消失败",
                                CancelStatus::Unconfirmed => "结果未确认",
                            },
                            self.records
                                .iter()
                                .find(|v| v.id == id)
                                .map_or("", |r| r.name.as_str()),
                            id
                        )
                    })
                    .collect();
                self.mode = Mode::Report;
                self.status = "关闭后刷新发出列表，请核对未确认项，勿重复提交".into();
                self.scroll = 0;
            }
            Reply::Error { code, message } => {
                if code == "share_code_required"
                    || code == "share_code_invalid" && self.mode == Mode::Code
                {
                    self.mode = Mode::Code;
                    self.code.clear();
                    if code == "share_code_required" {
                        return;
                    }
                } else if code == "share_unconfirmed" {
                    self.detail = None;
                    self.detail_id = None;
                    self.mode = Mode::Report;
                    self.report = vec!["请在发出的分享中核对结果，勿重复提交".into()];
                } else if self.mode == Mode::Cancel {
                    self.back_from_cancel();
                } else if matches!(
                    code.as_str(),
                    "share_expired"
                        | "share_cancelled"
                        | "share_access_denied"
                        | "share_verification_required"
                ) {
                    self.mode = Mode::Report;
                    self.report = vec![message];
                    self.scroll = 0;
                    self.input.clear();
                    self.code.clear();
                    self.folder = Directory::default();
                    self.history.clear();
                    return;
                }
                if self.mode == Mode::Settings {
                    self.focus = focus;
                }
                self.status = message;
            }
        }
    }
}
impl App {
    pub(super) fn start_share(&mut self, sources: Vec<Item>, mode: Mode) {
        let mut panel = Panel {
            sources,
            mode,
            ..Default::default()
        };
        if mode == Mode::Sent {
            self.share_action(&mut panel, Action::List(1))
        }
        self.share = Some(panel);
    }
    fn share_action(&mut self, p: &mut Panel, action: Action) {
        let id = self.next_id();
        if let Action::List(page) = action {
            p.loading = Some((id, page));
            p.list_status = "正在读取…".into();
            p.status.clear();
            self.outgoing.push(Request::Share { id, action });
            return;
        }
        p.pending = Some((id, action.clone()));
        // 创建表单在预检、提交期间隐藏焦点，失败或停止检查后恢复原位置。
        if p.mode != Mode::Settings {
            p.focus = None;
        }
        p.status = if matches!(action, Action::Check(_)) {
            "正在检查分享内容…"
        } else if action.writes() {
            "正在提交…"
        } else {
            "正在读取…"
        }
        .into();
        self.outgoing.push(Request::Share { id, action });
    }
    pub(super) fn share_reply(&mut self, id: u64, reply: Reply) {
        let Some(mut p) = self.share.take() else {
            return;
        };
        if let Some((expected, page)) = p.loading
            && expected == id
        {
            p.loading = None;
            p.list_reply(page, reply);
        } else if let Some((expected, action)) = p.pending.take() {
            if id != expected {
                p.pending = Some((expected, action));
            } else if let (Action::Check(_), Reply::Checked(items)) = (&action, &reply) {
                // 用户已在设置页提交。仅原预检的匹配回执可以触发一次创建。
                let create = Action::Create {
                    items: items.clone(),
                    days: p.days(),
                    no_code: p.no_code,
                };
                self.share_action(&mut p, create);
            } else {
                let cancelled = matches!(&reply, Reply::Cancelled(r)
                    if !r.is_empty() && r.iter().all(|(_, status)| *status == CancelStatus::Cancelled));
                // 管理列表只提供显示名。同一会话创建的目录和多项分享可按分享 ID 确认类型。
                if let (
                    Action::Create { items, .. },
                    Reply::Detail(Detail {
                        source: Source::Created { id, .. },
                        ..
                    }),
                ) = (&action, &reply)
                {
                    match items.as_slice() {
                        [item] if item.dir => {
                            self.share_kinds.insert(id.clone(), Kind::Folder);
                        }
                        [_, _, ..] => {
                            self.share_kinds.insert(id.clone(), Kind::Multiple);
                        }
                        _ => {}
                    }
                }
                if let Reply::Cancelled(results) = &reply {
                    for (id, status) in results {
                        if *status == CancelStatus::Cancelled {
                            self.share_kinds.remove(id);
                        }
                    }
                }
                p.respond(action, reply);
                if p.folder.all_pending {
                    if p.mode == Mode::Folder && p.status.is_empty() {
                        if let Some(next) = p.select_all() {
                            self.share_action(&mut p, next)
                        }
                    } else {
                        p.folder.all_pending = false;
                    }
                }
                if cancelled {
                    p.mode = Mode::Sent;
                    self.share_action(&mut p, Action::List(1));
                    self.notify(NoticeKind::Success, "已删除分享");
                }
            }
        }
        self.share = Some(p);
    }
    pub(super) fn sent_key(&mut self, key: K) {
        let Some(mut p) = self.share.take() else {
            return;
        };
        if key == K::Esc {
            if p.loading.take().is_some() {
                p.list_status = "已取消读取，请按 F5 刷新".into();
            } else if p.pending.is_some() {
                p.pending = None;
                p.folder.all_pending = false;
                p.status.clear();
            } else if !p.selected.is_empty() {
                p.selected.clear();
            } else {
                self.set_page(super::Page::More);
                return;
            }
        } else if p.pending.is_none()
            && (p.loading.is_none() || key == K::Char('o'))
            && let Some(action) = self.share_key(&mut p, key)
        {
            self.share_action(&mut p, action);
        }
        self.share = Some(p);
    }

    pub(super) fn sent_click(&mut self, index: usize, check: bool, double: bool) {
        let Some(p) = self.share.as_mut() else { return };
        if p.pending.is_some() || p.loading.is_some() || index >= p.records.len() {
            return;
        }
        p.sent.index = index;
        if check {
            self.sent_key(K::Char(' '))
        } else if double {
            self.sent_key(K::Enter)
        }
    }

    pub(super) fn share_input(&mut self, event: Event) {
        let Some(mut p) = self.share.take() else {
            return;
        };
        let mut key = match event {
            Event::Key(k)
                if k.kind == KeyEventKind::Press
                    && k.modifiers == KeyModifiers::SHIFT
                    && k.code == K::Tab =>
            {
                K::BackTab
            }
            Event::Key(k)
                if !k.modifiers.is_empty()
                    && !(k.modifiers == KeyModifiers::SHIFT
                        && (k.code == K::BackTab
                            || p.editing() && matches!(k.code, K::Char(_)))) =>
            {
                K::Null
            }
            Event::Key(k)
                if k.kind == KeyEventKind::Press
                    || k.kind == KeyEventKind::Repeat
                        && (matches!(k.code, K::Up | K::Down | K::Backspace)
                            || p.mode == Mode::Settings
                                && matches!(k.code, K::PageUp | K::PageDown)) =>
            {
                k.code
            }
            Event::Paste(s) if p.editing() && p.pending.is_none() => {
                p.paste(&s);
                K::Null
            }
            Event::Mouse(m) => match m.kind {
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
                    if p.mode == Mode::Settings =>
                {
                    if p.pending.is_none() {
                        p.scroll_paths(if m.kind == MouseEventKind::ScrollUp {
                            -1
                        } else {
                            1
                        });
                    }
                    K::Null
                }
                MouseEventKind::ScrollUp => K::Up,
                MouseEventKind::ScrollDown => K::Down,
                MouseEventKind::Down(MouseButton::Left) => match self
                    .hits
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(Position::new(m.column, m.row)))
                    .map(|(_, h)| *h)
                {
                    Some(Hit::Key(k)) => {
                        if p.browsing() {
                            p.focus = None;
                        }
                        k
                    }
                    Some(Hit::Input) if p.editing() && p.pending.is_none() => {
                        p.focus = None;
                        K::Null
                    }
                    Some(Hit::ShareExpiry(i))
                        if p.mode == Mode::Settings && p.pending.is_none() =>
                    {
                        p.setting = Setting::Expiry;
                        p.expiry = i;
                        p.focus = None;
                        K::Null
                    }
                    Some(Hit::Body) if p.mode == Mode::Settings && p.pending.is_none() => {
                        p.focus = None;
                        K::Null
                    }
                    Some(Hit::Check(n))
                        if p.mode == Mode::Folder
                            && p.pending.is_none()
                            && n < p.folder.nodes.len() =>
                    {
                        p.folder.index = n;
                        p.focus = None;
                        self.last_click = None;
                        K::Char(' ')
                    }
                    Some(Hit::Row(n))
                        if p.mode == Mode::Folder
                            && p.pending.is_none()
                            && n < p.folder.nodes.len() =>
                    {
                        let now = std::time::Instant::now();
                        let double = self.last_click.is_some_and(|(hit, time)| {
                            hit == Hit::Row(n)
                                && now.duration_since(time) <= std::time::Duration::from_millis(400)
                        });
                        self.last_click = Some((Hit::Row(n), now));
                        p.focus = None;
                        p.folder.index = n;
                        if double { K::Enter } else { K::Null }
                    }
                    Some(Hit::Row(n)) if p.pending.is_none() => {
                        if let Some(a) = p.move_to(n) {
                            self.share_action(&mut p, a)
                        }
                        K::Null
                    }
                    _ => K::Null,
                },
                _ => K::Null,
            },
            _ => K::Null,
        };
        p.expire_detail(chrono::Utc::now().timestamp());
        if let Some((_, action)) = &p.pending {
            if key == K::Esc && !action.writes() {
                p.pending = None;
                p.folder.all_pending = false;
                p.status.clear();
            }
            self.share = Some(p);
            return;
        }
        if p.mode == Mode::Settings {
            match p.settings_key(key) {
                K::Esc => return,
                K::F(9) => {
                    let check = Action::Check(p.sources.clone());
                    self.share_action(&mut p, check);
                }
                _ => {}
            }
            self.share = Some(p);
            return;
        }
        let buttons = p.buttons();
        if (p.editing() || p.browsing())
            && super::input::move_focus(
                &mut p.focus,
                buttons.len(),
                KeyEvent::new(key, KeyModifiers::NONE),
            )
        {
            self.share = Some(p);
            return;
        }
        if key == K::Enter
            && let Some((k, _, _)) = p.focus.and_then(|i| buttons.get(i))
        {
            key = *k
        }
        if p.browsing() && matches!(key, K::Char('d' | 's')) {
            let sources = p.selected_nodes();
            p.focus = None;
            p.copy_notice = None;
            p.status.clear();
            self.last_click = None;
            self.share = Some(p);
            if !sources.is_empty() {
                if key == K::Char('d') && self.download_dir().is_empty() {
                    self.operation(crate::protocol::Operation::Download, sources);
                } else if key == K::Char('d') {
                    self.prepare(crate::protocol::Draft {
                        op: crate::protocol::Operation::Download,
                        sources,
                        target: self.download_dir().to_owned(),
                    });
                } else {
                    self.operation(crate::protocol::Operation::SaveShare, sources);
                }
            }
            return;
        }
        if key == K::Esc {
            self.last_click = None;
            p.focus = None;
            p.copy_notice = None;
            p.status.clear();
            match p.mode {
                Mode::File => {
                    p.mode = Mode::Folder;
                    p.scroll = 0;
                }
                Mode::Code => {
                    p.code.clear();
                    p.mode = Mode::Input;
                }
                Mode::Cancel => p.back_from_cancel(),
                Mode::Detail if p.detail_id.is_some() => {
                    p.detail = None;
                    p.detail_id = None;
                    p.mode = Mode::Sent;
                }
                Mode::Report if !p.cancel.is_empty() => {
                    p.mode = Mode::Sent;
                    self.share_action(&mut p, Action::List(1))
                }
                Mode::Input | Mode::Folder | Mode::Report if self.page == super::Page::Shares => {
                    p.mode = Mode::Sent;
                    p.input.clear();
                    p.code.clear();
                    p.history.clear();
                    p.saving.clear();
                    p.folder = Directory::default();
                    p.report.clear();
                    p.scroll = 0;
                }
                _ => return,
            }
        } else if matches!(key, K::Tab | K::Right | K::BackTab | K::Left) {
            let n = buttons.len();
            let prev = matches!(key, K::BackTab | K::Left);
            p.focus = Some(p.focus.map_or(if prev { n - 1 } else { 0 }, |i| {
                (i + if prev { n - 1 } else { 1 }) % n
            }));
        } else if p.editing() {
            if let Some(a) = p.edit(key) {
                self.share_action(&mut p, a)
            }
        } else {
            let action = self.share_key(&mut p, key);
            if let Some(a) = action {
                self.share_action(&mut p, a)
            }
        }
        self.share = Some(p);
    }
    fn share_key(&mut self, p: &mut Panel, key: K) -> Option<Action> {
        use K::*;
        match (p.mode, key) {
            (Mode::Sent, Char('o')) => {
                p.status.clear();
                p.focus = None;
                p.cancel.clear();
                p.mode = Mode::Input;
            }
            (Mode::Sent, F(5)) => return Some(Action::List(1)),
            (Mode::Sent, Char(' ')) => {
                if let Some(r) = p.records.get(p.sent.index)
                    && !p.selected.remove(&r.id)
                {
                    p.selected.insert(r.id.clone());
                }
            }
            (Mode::Sent, Enter | Char('i')) => {
                return Some(Action::Detail(p.records.get(p.sent.index)?.id.clone()));
            }
            (Mode::Sent | Mode::Detail, Delete) if !p.records.is_empty() => {
                p.status.clear();
                p.copy_notice = None;
                p.cancel = p
                    .records
                    .iter()
                    .enumerate()
                    .filter(|(i, r)| match &p.detail_id {
                        Some(id) => r.id == *id,
                        None if p.selected.is_empty() => *i == p.sent.index,
                        None => p.selected.contains(&r.id),
                    })
                    .map(|(_, r)| r.clone())
                    .collect();
                if p.cancel.is_empty() {
                    p.status = "分享记录已变化，请刷新列表".into();
                    return None;
                }
                p.mode = Mode::Cancel;
                p.focus = Some(0);
                p.scroll = 0;
            }
            (Mode::Cancel, Char('y')) => {
                return Some(Action::Cancel(
                    p.cancel.iter().map(|r| r.id.clone()).collect(),
                ));
            }
            (Mode::Folder, Char(' ')) => {
                p.focus = None;
                let i = p.folder.index;
                if i < p.folder.nodes.len() && !p.folder.checked.remove(&i) {
                    p.folder.checked.insert(i);
                }
            }
            (Mode::Folder, Char('a')) if !p.folder.nodes.is_empty() => {
                p.focus = None;
                return p.select_all();
            }
            (Mode::Folder, Backspace) => {
                self.last_click = None;
                p.status.clear();
                p.copy_notice = None;
                p.focus = None;
                if let Some(prev) = p.history.pop() {
                    p.folder = prev
                }
            }
            (Mode::Folder, Enter | Char('i')) => {
                let row = p.folder.nodes.get(p.folder.index)?;
                self.last_click = None;
                p.status.clear();
                p.copy_notice = None;
                p.focus = None;
                if row.dir {
                    return Some(p.visit(row.path.clone(), 1));
                }
                p.mode = Mode::File;
                p.scroll = 0;
            }
            (Mode::Detail, Char('c')) => {
                let d = p.detail.as_ref()?;
                let url = d.url.as_ref()?;
                self.clipboard = Some(match &d.code {
                    Some(code) => format!("{url} 提取码：{code}"),
                    None => url.clone(),
                });
            }
            (Mode::Sent, _) => {
                let delta = super::input::movement(key)?;
                return p.move_to(p.sent.index.saturating_add_signed(delta));
            }
            (_, Up | Down | PageUp | PageDown | Home | End) => {
                let i = p.cursor();
                return p.move_to(match key {
                    Up => i.saturating_sub(1),
                    Down => i + 1,
                    PageUp => i.saturating_sub(if p.mode == Mode::Folder {
                        p.folder.visible.max(1)
                    } else {
                        8
                    }),
                    PageDown => {
                        i + if p.mode == Mode::Folder {
                            p.folder.visible.max(1)
                        } else {
                            8
                        }
                    }
                    Home => 0,
                    _ => p.count(),
                });
            }
            _ => {}
        }
        None
    }
}
