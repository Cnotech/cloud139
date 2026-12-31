use serde::{Deserialize, Serialize};
pub(crate) mod share;
pub(crate) mod wire;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Item {
    pub id: String,
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub size: Option<u64>,
    pub modified: Option<i64>,
    pub remaining_days: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Operation {
    Upload,
    Download,
    SaveShare,
    Mkdir,
    Rename,
    Copy,
    Move,
    Remove,
    Restore,
    Purge,
    Sync(RuleSpec),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleSpec {
    pub name: String,
    pub local: String,
    pub cloud: String,
    pub upload: bool,
    pub interval_minutes: u32,
    #[serde(default = "default_stability")]
    pub stable_for: u32,
    pub excludes: Vec<String>,
}
impl RuleSpec {
    pub(crate) fn same_roots(&self, other: &Self) -> bool {
        self.upload == other.upload && self.local == other.local && self.cloud == other.cloud
    }

    pub(crate) fn same_scan(&self, other: &Self) -> bool {
        self.same_roots(other)
            && self.excludes == other.excludes
            && self.stable_for == other.stable_for
    }
}

pub(crate) fn default_stability() -> u32 {
    60
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Draft {
    pub op: Operation,
    pub sources: Vec<Item>,
    pub target: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Decision {
    Apply,
    Skip,
    KeepBoth,
    Rename(String),
    Overwrite,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanRow {
    pub source: Item,
    pub target: String,
    pub note: String,
    pub decision: Decision,
    pub choices: Vec<Decision>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    pub rows: Vec<PlanRow>,
    pub summary: String,
    pub metrics: Vec<PlanMetric>,
    pub available: Option<u64>,
    pub offset: usize,
}

// 只在首屏发送紧凑的统计信息，切页时仅获取该页路径、说明和可选操作。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanMetric {
    #[serde(rename = "d")]
    pub decision: Decision,
    #[serde(rename = "p")]
    pub parent: Option<usize>,
    #[serde(rename = "s")]
    pub size: Option<u64>,
    #[serde(rename = "k")]
    pub kind: PlanKind,
    #[serde(rename = "c")]
    pub conflict: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PlanKind {
    Deferred,
    File,
    Directory,
    Merge,
    Empty,
}
pub const PLAN_PAGE: usize = 128;
pub const TASK_PAGE: usize = 128;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Manual,
    Upload,
    Download,
    Sync,
    Unknown,
    Done,
    Hidden,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TaskQuery {
    pub filter: Filter,
    pub rule: Option<String>,
    pub page: u32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Totals {
    // 包含页码和筛选范围，用于拒绝迟到的快照。
    pub query: TaskQuery,
    pub running: usize,
    pub waiting: usize,
    pub paused: usize,
    pub background: Vec<Background>,
    // 工具栏按筛选结果跨页判断，退出提示仍使用整个队列的计数。
    pub has_active: bool,
    pub has_paused: bool,
    pub has_done: bool,
    pub more: bool,
    pub files_changed: u64,
    // 只在收到连续的单次变更时用于精确刷新，路径未知时保守失效。
    pub changed_paths: Vec<String>,
    pub trash_changed: u64,
}

// 后台操作按批次独立汇报，不受传输页筛选和翻页影响。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Background {
    pub job: String,
    pub op: Operation,
    pub total: usize,
    pub done: usize,
    pub pending: usize,
    pub running: usize,
    pub checking: usize,
    pub unknown: usize,
    pub skipped: usize,
    pub label: String,
    pub offset: Option<usize>,
    pub objects: Vec<String>,
    pub issues: Vec<String>,
}

impl Background {
    pub fn removable(&self) -> bool {
        self.pending == 0 && self.unknown == 0
    }

    pub fn failed(&self) -> usize {
        self.total
            .saturating_sub(self.pending + self.done + self.unknown + self.skipped)
    }
}

impl Draft {
    pub(crate) fn share_download(&self) -> bool {
        self.op == Operation::Download
            && self
                .sources
                .first()
                .is_some_and(|s| s.id.starts_with("share:"))
    }
}
impl Operation {
    pub fn background(&self) -> bool {
        matches!(
            self,
            Self::Mkdir
                | Self::Rename
                | Self::SaveShare
                | Self::Copy
                | Self::Move
                | Self::Remove
                | Self::Restore
                | Self::Purge
        )
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Evidence {
    pub created: i64,
    pub modified: Option<i64>,
    pub attempt: u64,
    pub hash: Option<String>,
    pub existing_hash: Option<String>,
    pub receipts: usize,
    pub hidden: bool,
    pub blocked: bool,
    pub failed_parent: Option<Box<Task>>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Status {
    Deferred,
    Waiting,
    Running,
    Paused,
    Failed,
    Unknown,
    Done,
    Cancelled,
    Skipped,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub evidence: Evidence,
    pub op: Operation,
    pub id: String,
    pub job: String,
    pub rule: Option<String>,
    pub name: String,
    pub source: String,
    pub target: String,
    pub status: Status,
    pub bytes: u64,
    pub total: Option<u64>,
    pub detail: String,
    pub revision: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub last_attempt: Option<i64>,
    pub last_success: Option<i64>,
    pub next_run: i64,
    pub issues: usize,
    pub breakdown: [usize; 5],
    pub delayed: [usize; 3],
    pub stable_at: Option<i64>,
    pub last_error: Option<String>,
    pub id: String,
    pub spec: RuleSpec,
    pub paused: bool,
    pub detail: String,
    pub revision: u64,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Action {
    Pause,
    Resume,
    Cancel,
    Retry,
    Up,
    Down,
    Recheck,
    Forget,
    Release,
    Clear,
    RunNow,
    Delete,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Scope {
    All,
    Filtered(Filter),
    Job(String),
    Task(String),
    Rule(String),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Write {
    ClearBackground {
        jobs: Vec<String>,
    },
    RecheckBackground {
        job: String,
    },
    Rename {
        source: Item,
        name: String,
    },
    EditRule {
        id: String,
        revision: u64,
        spec: Box<RuleSpec>,
        plan: Option<String>,
    },
    CreateRule {
        plan: String,
        decisions: Vec<Decision>,
        name: String,
        interval_minutes: u32,
    },
    Commit {
        plan: String,
        decisions: Vec<Decision>,
    },
    Control {
        scope: Scope,
        action: Action,
        revision: u64,
    },
    SetLimit {
        limit: u8,
        revision: u64,
    },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub totals: Totals,
    pub limit: u8,
    pub revision: u64,
    pub tasks: Vec<Task>,
    pub rules: Vec<Rule>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum View {
    Directory(String),
    Search { path: String, keyword: String },
    Trash,
    Local(String),
}
#[derive(Clone, Serialize, Deserialize)]
pub struct LoginToken(pub String);

impl std::fmt::Debug for LoginToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LoginToken(***)")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum LoginStatus {
    Qr(String),
    Scanned,
    Verifying,
    Verified,
    Failed(String),
    Saved { changed: bool },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalFilter {
    pub view: u64,
    pub keyword: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    Share {
        id: u64,
        action: share::Action,
    },
    Shutdown,
    LoginCancel,
    Login {
        id: u64,
        token: Option<LoginToken>,
    },
    SaveLogin(u64),
    Quota,
    Browse {
        view: u64,
        query: View,
        page: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        directory_id: Option<String>,
        folders_only: bool,
        local_filter: Option<LocalFilter>,
        order: cloud139::list::ListOrder,
    },
    Prepare(Draft),
    PrepareShare {
        draft: Draft,
        access: share::Access,
    },
    PrepareRuleEdit {
        id: String,
        spec: RuleSpec,
    },
    PrepareConflict {
        task: String,
    },
    CancelPrepare,
    Tasks(TaskQuery),
    BackgroundPage(Option<(String, usize)>),
    PreviewPage {
        plan: String,
        offset: usize,
    },
    Discard(String),
    Write {
        id: String,
        write: Write,
    },
    Lookup(String),
}
pub const VERIFYING_ACCOUNT: &str = "正在核验账号…";
pub const INVALID_DEFAULT_CONFIG: &str =
    "配置格式错误，请修复或停服后在服务主机运行 cloud139 clean，仅勾选损坏的配置";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Account {
    Missing,
    Ready,
    Invalid(String),
    Expired,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Event {
    Share {
        id: u64,
        reply: share::Reply,
    },
    ServerStopping,
    Heartbeat,
    Connected {
        peer: String,
        server_version: semver::Version,
        config_path: String,
        home_dir: Option<String>,
        local: bool,
    },
    Disconnected(String),
    Fatal(String),
    Snapshot {
        epoch: u64,
        account: Account,
        username: Option<String>,
        state: State,
    },
    Login {
        id: u64,
        status: LoginStatus,
    },
    Quota {
        used: u64,
        total: u64,
    },
    Page {
        view: u64,
        path: String,
        page: u32,
        items: Vec<Item>,
        more: bool,
        total: Option<u64>,
    },
    PageError {
        view: u64,
        message: String,
    },
    Preview(Plan),
    PreviewPage {
        plan: String,
        offset: usize,
        rows: Vec<PlanRow>,
    },
    PrepareCancelled,
    Receipt {
        id: String,
        accepted: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        background: Option<Background>,
        message: String,
    },
    Error(String),
}
