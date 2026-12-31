mod background;
mod details;
mod dialogs;
mod download;
mod exit;
mod input;
mod login;
mod menu;
mod navigation;
mod network;
mod pages;
mod paths;
mod picker_filter;
mod rates;
mod rule_editor;
pub(super) use rule_editor::RuleEditor;
mod service_path;
pub(super) mod share;
mod sort;
mod submission;

use std::{collections::HashSet, time::Instant};

use cloud139::list::ListOrder;
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

pub(super) use background::Activity;
pub(super) use details::Content;
pub(super) use exit::ExitPrompt;
pub(super) use login::LoginDialog;
pub(super) use menu::FileMenu;
pub(super) use service_path::service_parent;
pub(super) use sort::{SORTS, SortMenu};

use crate::protocol::{
    Account, Decision, Draft, Item, Plan, Request, Rule, RuleSpec, State, Status, Task, TaskQuery,
    View,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Files,
    Transfers,
    Sync,
    Trash,
    More,
    Shares,
    Settings,
}

impl Page {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Files => "我的文件",
            Self::Transfers => "传输",
            Self::Sync => "同步",
            Self::Trash => "回收站",
            Self::More => "更多",
            Self::Shares => "分享管理",
            Self::Settings => "设置",
        }
    }

    pub(super) fn shortcut(self) -> Option<char> {
        Some(match self {
            Self::Files => '1',
            Self::Transfers => '2',
            Self::Sync => '3',
            Self::Trash => '4',
            Self::More => '5',
            Self::Shares => return None,
            Self::Settings => '6',
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Cursor {
    pub index: usize,
    pub top: usize,
}

impl Cursor {
    fn shift(&mut self, delta: isize, count: usize) {
        self.index = self
            .index
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
    }

    pub(super) fn fit(&mut self, count: usize, height: usize) {
        self.index = self.index.min(count.saturating_sub(1));
        if height > 0 {
            self.top = self
                .top
                .min(self.index)
                .max(self.index.saturating_sub(height - 1));
        }
    }
}

#[derive(Clone)]
pub(super) struct Listing {
    pub id: u64,
    pub query: View,
    directory_id: Option<String>,
    pub path: String,
    pub items: Vec<Item>,
    pub checked: HashSet<String>,
    pub order: ListOrder,
    // 排序后尚未重新加载的已选项，保留原操作范围。
    off_page: Vec<Item>,
    pub cursor: Cursor,
    pub more: bool,
    pub page: u32,
    pub total: Option<u64>,
    pub pending: Option<u32>,
    pub error: Option<String>,
    pub stale: bool,
    refresh: Option<Refresh>,
    anchor: Option<String>,
    restoring: HashSet<String>,
}

#[derive(Clone, Copy)]
pub(super) enum Row<'a> {
    Parent,
    Entry(&'a Item),
    More,
}

#[derive(Clone)]
enum Refresh {
    Waiting(Instant),
    Visible,
}

impl Listing {
    // 刷新期间保留最近一次成功的页面。替换请求标识，丢弃旧分页和目录标识。
    fn restart(&mut self, id: u64, parent: bool) {
        if let Some(item) = self.focused(parent).filter(|item| !item.id.is_empty()) {
            self.anchor = Some(item.id.clone());
        }
        self.restoring.extend(self.checked.iter().cloned());
        self.stale |= self.page > 0;
        self.id = id;
        self.directory_id = None;
        self.pending = None;
    }

    fn manual_refresh(&mut self) {
        if self.stale {
            self.refresh = Some(Refresh::Waiting(
                Instant::now() + std::time::Duration::from_millis(500),
            ));
        }
    }
    fn tick_refresh(&mut self, now: Instant) -> bool {
        if matches!(self.refresh,Some(Refresh::Waiting(at)) if now>=at) {
            self.refresh = Some(Refresh::Visible);
            return true;
        }
        false
    }
    pub(super) fn refreshing(&self) -> bool {
        matches!(self.refresh, Some(Refresh::Visible))
    }

    fn new(id: u64, query: View) -> Self {
        let path = match &query {
            View::Directory(path) | View::Local(path) | View::Search { path, .. } => path.clone(),
            View::Trash => String::new(),
        };
        Self {
            id,
            query,
            directory_id: None,
            path,
            items: Vec::new(),
            checked: HashSet::new(),
            order: ListOrder::default(),
            off_page: Vec::new(),
            cursor: Cursor::default(),
            more: false,
            page: 0,
            total: None,
            pending: None,
            error: None,
            stale: false,
            refresh: None,
            anchor: None,
            restoring: HashSet::new(),
        }
    }

    // 只复用当前云端列表的真实目录标识，搜索结果使用的是临时标识。
    fn child(&self, id: u64, item: &Item) -> Self {
        if matches!(self.query, View::Local(_)) {
            return Self::new(id, View::Local(item.path.clone()));
        }
        let mut child = Self::new(id, View::Directory(item.path.clone()));
        if matches!(self.query, View::Directory(_))
            && !self.stale
            && !item.id.is_empty()
            && !item.id.starts_with("search:")
        {
            child.directory_id = Some(item.id.clone());
        }
        child
    }

    pub(super) fn count(&self, parent: bool) -> usize {
        self.items.len() + usize::from(parent) + usize::from(self.more)
    }

    pub(super) fn row(&self, index: usize, parent: bool) -> Option<Row<'_>> {
        if parent && index == 0 {
            return Some(Row::Parent);
        }
        let index = index - usize::from(parent);
        if let Some(item) = self.items.get(index) {
            Some(Row::Entry(item))
        } else if self.more && index == self.items.len() {
            Some(Row::More)
        } else {
            None
        }
    }

    fn advance(&mut self, delta: isize, parent: bool) -> Option<(u64, u32)> {
        self.cursor.shift(delta, self.count(parent));
        (delta > 0
            && self.more
            && !self.stale
            && self.pending.is_none()
            && self.error.is_none()
            && self.cursor.index + 5 >= self.count(parent))
        .then_some((self.id, self.page + 1))
    }

    fn focused(&self, parent: bool) -> Option<&Item> {
        match self.row(self.cursor.index, parent) {
            Some(Row::Entry(item)) => Some(item),
            _ => None,
        }
    }

    fn selection(&self, parent: bool) -> Vec<Item> {
        if self.stale {
            Vec::new()
        } else if self.checked.is_empty() {
            self.focused(parent).cloned().into_iter().collect()
        } else {
            self.checked_items()
        }
    }

    fn checked_items(&self) -> Vec<Item> {
        if self.checked.is_empty() {
            return Vec::new();
        }
        self.items
            .iter()
            .chain(&self.off_page)
            .filter(|item| self.checked.contains(&item.id))
            .cloned()
            .collect()
    }

    fn clear_selection(&mut self) {
        self.checked.clear();
        self.off_page.clear();
        self.restoring.clear();
    }

    // 只在已选项进入新页时替换其快照，读到末页后丢弃已不存在的条目。
    fn restore_sorted_selection(&mut self, items: &[Item], more: bool) {
        if self.off_page.is_empty() {
            return;
        }
        let arrived: HashSet<_> = items.iter().map(|item| &item.id).collect();
        self.off_page.retain(|item| {
            let loaded = arrived.contains(&item.id);
            if loaded || more {
                self.checked.insert(item.id.clone());
            } else {
                self.checked.remove(&item.id);
            }
            more && !loaded
        });
    }

    fn toggle(&mut self, parent: bool) {
        let Some(id) = self
            .focused(parent)
            .map(|item| item.id.clone())
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        if !self.checked.remove(&id) {
            self.checked.insert(id);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Nav(Page),
    NavArea,
    ShareExpiry(usize),
    Body,
    Input,
    Key(KeyCode),
    Row(usize),
    Check(usize),
    PickerRow(usize),
    PickerCheck(usize),
    DialogButton(usize),
    PlanRow(usize),
    ConflictChoice(usize),
    Sort(ListOrder),
    BackgroundRow(usize),
    RuleMenu(usize),
    RuleField(usize),
}

pub(super) struct Picker {
    pub title: &'static str,
    pub listing: Listing,
    pub filter: picker_filter::PickerFilter,
    pub purpose: PickPurpose,
    pub selected: Vec<Item>,
    pub chosen: Option<Cursor>,
    pub cloud_target: Option<String>,
    pub actions: Vec<(&'static str, &'static str, KeyCode)>,
    pub button: Option<usize>,
}

#[derive(Clone)]
pub(super) enum PickPurpose {
    Source,
    PickerTarget,
    Draft(Draft),
    Retarget(Draft),
    DefaultDownload,
    RuleLocal(RuleSpec),
    RuleCloud(RuleSpec),
}

#[derive(Clone)]
pub(super) enum Field {
    Path,
    Search { scoped: bool },
    PickerPath,
    UploadPath,
    Name(Draft),
    Parallel,
    RuleName,
    RuleInterval,
    RuleStability,
    RulePattern { index: Option<usize>, regex: bool },
    DecisionName { row: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quit {
    Client,
    Server,
    ServerStopping,
}

#[derive(Clone)]
pub(super) enum Choice {
    Close,
    RuleRecord,
    EditRule,
    ExitClient,
    AskShutdown,
    Shutdown,
    Write(crate::protocol::Write),
    Operation(crate::protocol::Operation, Vec<Item>),
    NewRule(bool),
    TaskMore(Vec<(&'static str, Choice)>),
    LocateRule(String),
    RuleTasks(String, bool),
    FailedParent(Box<Task>),
    RuleDelete(Rule),
    TaskCancel(Task),
    ClearTask {
        id: String,
        name: String,
        revision: u64,
    },
    TaskForget(Task),
    Release(Task),
    ReviewConflict(Task),
    TaskTarget(Task),
    CopyPath(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReviewAction {
    Advanced,
    Cancel,
    Back,
    Retarget,
    Recheck,
    Commit,
}

pub(super) enum Dialog {
    Advanced(Box<RuleEditor>),
    Login(LoginDialog),
    Background(Activity),
    Files(FileMenu),
    Sort(SortMenu),
    TaskMenu {
        actions: Vec<(&'static str, Choice)>,
        selected: usize,
    },
    Text {
        title: String,
        content: Content,
        scroll: usize,
        buttons: Vec<(&'static str, Choice)>,
        button: usize,
        danger: bool,
        notice: Option<Notice>,
    },
    Input {
        title: &'static str,
        value: String,
        at: usize,
        field: Field,
        button: Option<usize>,
    },
    Picker(Box<Picker>),
    Checking(Box<Check>),
    Review {
        draft: Draft,
        plan: Plan,
        conflict_task: Option<String>,
        decisions: Vec<Decision>,
        summary: Option<(String, bool, usize)>,
        loading: Option<usize>,
        cursor: Cursor,
        button: usize,
    },
}

impl Dialog {
    fn notice_mut(&mut self) -> Option<&mut Option<Notice>> {
        match self {
            Self::Text { notice, .. } | Self::Files(FileMenu { notice, .. }) => Some(notice),
            _ => None,
        }
    }
}

use crate::protocol::{Filter, Totals};
impl Filter {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Manual => "手动传输",
            Self::Upload => "手动上传",
            Self::Download => "手动下载",
            Self::Sync => "同步传输",
            Self::Unknown => "待处理",
            Self::Done => "已完成",
            Self::Hidden => "已结束跟踪",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::All => Self::Manual,
            Self::Manual => Self::Upload,
            Self::Upload => Self::Download,
            Self::Download => Self::Sync,
            Self::Sync => Self::Unknown,
            Self::Unknown => Self::Done,
            Self::Done => Self::Hidden,
            Self::Hidden => Self::All,
        }
    }

    fn matches(self, task: &Task) -> bool {
        match self {
            Self::All => true,
            Self::Manual => task.rule.is_none(),
            Self::Upload => {
                matches!(task.op, crate::protocol::Operation::Upload) && task.rule.is_none()
            }
            Self::Download => {
                matches!(task.op, crate::protocol::Operation::Download) && task.rule.is_none()
            }
            Self::Sync => task.rule.is_some(),
            Self::Unknown => task.status == Status::Unknown || sync_conflict(task),
            Self::Done => task.status == Status::Done,
            Self::Hidden => task.evidence.hidden,
        }
    }
}

pub(super) struct Check {
    editing: Option<String>,
    pub draft: Draft,
    pub conflict: Option<String>,
    pub error: Option<String>,
    verifying: Option<(Plan, usize)>,
    review_only: bool,
}

pub(super) struct Submission {
    id: String,
    close: usize,
    discard_on_failure: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum NoticeKind {
    Hint,
    Success,
    Warning,
    Error,
}

pub(super) struct Notice {
    pub text: String,
    pub kind: NoticeKind,
    expires: Instant,
}

impl Notice {
    fn new(kind: NoticeKind, text: impl Into<String>) -> Self {
        let seconds = if kind >= NoticeKind::Warning { 5 } else { 3 };
        Self {
            kind,
            text: text.into(),
            expires: Instant::now() + std::time::Duration::from_secs(seconds),
        }
    }

    fn expire(slot: &mut Option<Self>, now: Instant) -> bool {
        slot.take_if(|n| now >= n.expires).is_some()
    }
}

pub(super) struct App {
    pub page: Page,
    pub nav: bool,
    pub more_open: bool,
    pub wide: bool,
    pub small: bool,
    pub color: bool,
    pub emoji: bool,
    pub connected: bool,
    pub peer: String,
    pub server_version: Option<super::version::ServerVersion>,
    pub update: super::version::Update,
    initial_version_warning: bool,
    pub config_path: Option<String>,
    pub account: Account,
    pub username: Option<String>,
    pub message: String,
    pub notice: Option<Notice>,
    pub background_notice: Option<background::Feedback>,
    pub quota: Option<(u64, u64)>,
    refresh_due: Option<Instant>,
    files_due: bool,
    trash_due: bool,
    quota_due: bool,
    pub files: Listing,
    back: Vec<Listing>,
    pub trash: Listing,
    pub totals: Totals,
    pub tasks: Vec<Task>,
    pub pending_tasks: Option<TaskQuery>,
    pub rates: rates::Rates,
    pub rules: Vec<Rule>,
    pub transfer: Cursor,
    pub sync: Cursor,
    pub settings: Cursor,
    pub filter: Filter,
    pub rule_scope: Option<String>,
    pub revision: u64,
    pub limit: u8,
    default_download: String,
    download: Option<String>,
    pub dialogs: Vec<Dialog>,
    pub hits: Vec<(Rect, Hit)>,
    pub quit: Option<Quit>,
    pub clipboard: Option<String>,
    pub share: Option<share::Panel>,
    pub share_kinds: std::collections::HashMap<String, share::Kind>,
    share_unconfirmed: bool,
    pub fatal: Option<String>,
    pub tools: Option<usize>,
    epoch: Option<u64>,
    pub(super) local: bool,
    pub order: ListOrder,
    pub sorting: Option<(u64, ListOrder)>,
    next_view: u64,
    outgoing: Vec<Request>,
    cancelling: bool,
    manual_rule_name: bool,
    created_rule: Option<String>,
    pub submitting: Option<Submission>,
    pub dialog_error: Option<String>,
    last_click: Option<(Hit, Instant)>,
}

impl App {
    pub(super) fn new(local: bool) -> Self {
        Self {
            page: Page::Files,
            nav: false,
            more_open: false,
            wide: false,
            small: false,
            color: !env_flag("NO_COLOR"),
            emoji: !env_flag("NO_EMOJI"),
            connected: false,
            peer: String::new(),
            server_version: None,
            update: super::version::Update::Checking,
            initial_version_warning: true,
            config_path: None,
            account: Account::Missing,
            username: None,
            message: String::new(),
            notice: None,
            background_notice: None,
            quota: None,
            refresh_due: None,
            files_due: false,
            trash_due: false,
            quota_due: false,
            files: Listing::new(1, View::Directory("/".into())),
            back: Vec::new(),
            trash: Listing::new(2, View::Trash),
            totals: Totals::default(),
            tasks: Vec::new(),
            pending_tasks: None,
            rates: rates::Rates::default(),
            rules: Vec::new(),
            transfer: Cursor::default(),
            sync: Cursor::default(),
            settings: Cursor::default(),
            filter: Filter::All,
            rule_scope: None,
            revision: 0,
            limit: 5,
            default_download: String::new(),
            download: None,
            dialogs: Vec::new(),
            hits: Vec::new(),
            quit: None,
            clipboard: None,
            share: None,
            share_kinds: Default::default(),
            share_unconfirmed: false,
            fatal: None,
            tools: None,
            epoch: None,
            local,
            order: ListOrder::default(),
            sorting: None,
            next_view: 3,
            outgoing: Vec::new(),
            cancelling: false,
            manual_rule_name: false,
            created_rule: None,
            submitting: None,
            dialog_error: None,
            last_click: None,
        }
    }

    pub(super) fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.outgoing)
    }

    pub(super) fn ready(&self) -> bool {
        self.connected && self.account == Account::Ready
    }

    pub(super) fn notify(&mut self, kind: NoticeKind, text: impl Into<String>) {
        let now = Instant::now();
        if !self.ready()
            || self
                .notice
                .as_ref()
                .is_some_and(|old| old.kind > kind && old.expires > now)
        {
            return;
        }
        self.notice = Some(Notice::new(kind, text));
    }

    pub(super) fn copy_notice(&mut self, kind: NoticeKind, text: &str) {
        if let Some(panel) = &mut self.share
            && panel.mode == share::Mode::Detail
        {
            let message = if kind != NoticeKind::Success {
                text
            } else if panel.detail.as_ref().is_some_and(|d| d.code.is_some()) {
                "已复制链接及提取码"
            } else {
                "已复制链接"
            };
            panel.status.clear();
            panel.copy_notice = Some(Notice::new(kind, message));
            return;
        }
        if kind == NoticeKind::Success && matches!(self.dialogs.last(), Some(Dialog::Files(_))) {
            self.close_dialog();
            self.notify(kind, text);
        } else if let Some(notice) = self.dialogs.last_mut().and_then(Dialog::notice_mut) {
            *notice = Some(Notice::new(kind, text));
        }
    }

    pub(super) fn expire_notice(&mut self, now: Instant) -> bool {
        self.flush_refresh(now);
        let mut changed = self.files.tick_refresh(now) | self.trash.tick_refresh(now);
        changed |= Notice::expire(&mut self.notice, now);
        if let Some(panel) = &mut self.share {
            changed |= Notice::expire(&mut panel.copy_notice, now);
        }
        changed |= self
            .background_notice
            .take_if(|feedback| feedback.notice.expires <= now)
            .is_some();
        for notice in self.dialogs.iter_mut().filter_map(Dialog::notice_mut) {
            changed |= Notice::expire(notice, now);
        }
        changed
    }

    pub(super) fn has_parent(&self) -> bool {
        !self.back.is_empty()
            || matches!(&self.files.query, View::Search { .. })
            || matches!(&self.files.query, View::Directory(path) if path != "/")
    }

    fn task_page(&mut self, page: u32) {
        let query = TaskQuery {
            filter: self.filter,
            rule: self.rule_scope.clone(),
            page,
        };
        self.pending_tasks = Some(query.clone());
        self.outgoing.push(Request::Tasks(query));
    }

    pub(super) fn loading_filter(&self) -> bool {
        self.pending_tasks.as_ref().is_some_and(|next| {
            let current = &self.totals.query;
            next.page == current.page || next.filter != current.filter || next.rule != current.rule
        })
    }

    pub(super) fn filtered_tasks(&self) -> impl Iterator<Item = &Task> {
        // 规则待处理页由服务端按暂缓轮次等条件筛选，切换查询时不能复用旧页。
        let issues = self.rule_scope.is_some() && self.filter == Filter::Unknown;
        let query = &self.totals.query;
        self.tasks.iter().filter(move |task| {
            if self.rule_scope.is_some() && task.rule != self.rule_scope {
                return false;
            }
            if issues {
                query.filter == self.filter && query.rule == self.rule_scope
            } else {
                self.filter.matches(task)
            }
        })
    }
}

impl Picker {
    pub(super) fn is_source(&self) -> bool {
        matches!(self.purpose, PickPurpose::Source)
    }
}

pub(super) fn picker_parent(picker: &Picker) -> bool {
    if picker.filtering() {
        return false;
    }
    let path = &picker.listing.path;
    if matches!(picker.listing.query, View::Local(_)) {
        service_path::service_parent(path).is_some()
    } else {
        !path.is_empty() && path != "/"
    }
}

pub(super) fn sync_conflict(task: &Task) -> bool {
    task.status == Status::Skipped
        && task.rule.is_some()
        && (task.detail.starts_with("目标已存在") || task.detail.starts_with("目标端已变化"))
}

fn env_flag(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}
