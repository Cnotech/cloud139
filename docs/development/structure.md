# 项目结构

## CLI

`cloud139-cli` 构建名为 `cloud139` 的可执行文件，依赖交互库 `cloud139-interactive` 和个人云库 `cloud139`。交互库依赖个人云库。工作区默认构建 CLI。依赖及平台条件见 [CLI](../../packages/cli/Cargo.toml)、[交互库](../../packages/interactive/Cargo.toml)和[个人云库](../../packages/lib/Cargo.toml)的清单，锁定版本见 [Cargo.lock](../../Cargo.lock)。

| 位置 | 职责 |
| --- | --- |
| [`src/main.rs`](../../packages/cli/src/main.rs) 和 [`src/cli.rs`](../../packages/cli/src/cli.rs) | 进程入口、clap 参数声明、退出码 |
| [`src/logger/`](../../packages/cli/src/logger/) | 日志初始化、库日志接入、终端诊断和文件写入。[`file.rs`](../../packages/cli/src/logger/file.rs) 负责创建日志文件并检查路径冲突 |
| [`src/commands/`](../../packages/cli/src/commands/) | `mod.rs` 负责分发和共用配置准备。各子命令适配参数、提供命令专属诊断、调用公开客户端并交付结果 |
| [`src/error.rs`](../../packages/cli/src/error.rs) | 命令退出码、原始错误链和诊断上下文 |
| [`src/config/`](../../packages/cli/src/config/) | 将 CLI 的可选配置路径映射为库的 `ConfigStore` |
| [`src/presentation/`](../../packages/cli/src/presentation/) | 定义 `Present`，提供控制台输出、通用操作结果和[错误诊断](../../packages/cli/src/presentation/error.rs) |
| [`presentation/output/`](../../packages/cli/src/presentation/output/) | 各子命令的结果与预览，由 `commands/mod.rs` 统一调用 `result.present`。目录上传失败的汇总和明细由 [`upload.rs`](../../packages/cli/src/presentation/output/upload.rs) 展示 |
| [`presentation/format/`](../../packages/cli/src/presentation/format/) | 表格布局、边框和修改时间格式化 |
| [`presentation/progress/`](../../packages/cli/src/presentation/progress/) | 传输统计、进度框和终端原生进度通知 |
| [`presentation/prompt/`](../../packages/cli/src/presentation/prompt/) | 扫码登录、登录等待提示和删除确认 |

CLI 和交互服务通过 `ConfigStore` 使用显式配置路径，省略时先查找启动目录，配置缺失才查找用户配置目录。库管理配置路径绑定、持锁原子保存和续期写回。删除和同步的参数前置检查在续期前执行。库操作入口校验外部配置的 `storage_type`，内部调用可复用 `PersonalConfig`。

## 交互模式

`cloud139-interactive` 是随 `cloud139-cli` 一同发布的内部组件，公开接口供同版本 CLI 使用，不承诺面向第三方的 API 稳定性。自动连接时若未发现运行中的实例，[服务发现模块](../../packages/interactive/src/server/discovery.rs)会用当前可执行文件启动 `interactive --server --config <路径>`，并等待标准输出中的就绪信息。显式连接直接使用指定的服务。

零参数启动和显式 `interactive` 进入交互模式。`login qrcode` 复用交互包的扫码面板，一次性命令不依赖后台服务。

| 位置 | 职责 |
| --- | --- |
| [交互入口](../../packages/interactive/src/lib.rs)、[终端](../../packages/interactive/src/tui/) | 维护终端模式、焦点、目录和搜索视图、扫码和确认弹窗 |
| [登录组件](../../packages/interactive/src/ui/login/) | 首次登录、重新登录和 `login qrcode` 共用二维码编码、布局和扫码状态。交互模式绑定键鼠操作，CLI 将面板写入 stderr |
| [客户端](../../packages/interactive/src/client/)、[协议](../../packages/interactive/src/protocol/) | 建立连接、接收快照、关联请求，断线后按原编号查询未确认操作 |
| [服务端](../../packages/interactive/src/server/)、[路径](../../packages/interactive/src/paths/) | 按配置路径管理实例和监听端口，核验账号、保护服务主机文件、管理各会话的分页游标 |
| [存储](../../packages/interactive/src/store/)、[队列](../../packages/interactive/src/queue/)、[同步](../../packages/interactive/src/sync/) | 持久化请求、批次和执行回执，调度手动任务和单向规则，重启后核查中断步骤 |

显式连接的配置、云盘操作和本地文件都由服务主机管理。连接令牌授予服务用户权限，协议使用明文。跨机部署请通过 [SSH 转发或受保护的专网](../specs/interactive/interactive-prd.md#3-客户端与后台服务) 连接。

## 库

| 位置 | 职责 |
| --- | --- |
| [`src/config/`](../../packages/lib/src/config/) | `ConfigStore` 路径绑定、TOML 读写、原子保存、持锁续期和个人云配置校验 |
| [`src/error/`](../../packages/lib/src/error/) | 客户端和配置错误、云端诊断和目录上传失败明细 |
| [`src/instance/`](../../packages/lib/src/instance/) | 公开客户端，复用配置及传输进度工厂 |
| [`src/client/`](../../packages/lib/src/client/) 和 [`src/protocol.rs`](../../packages/lib/src/protocol.rs) | 认证、HTTP 与签名、个人云请求和协议常量 |
| [`src/services/`](../../packages/lib/src/services/) | 文件和目录操作、传输与同步 |
| [`src/utils/`](../../packages/lib/src/utils/) | 本地和云端路径处理、[路径过滤](../../packages/lib/src/utils/path_filter.rs)、[本地文件版本与缓存](../../packages/lib/src/utils/file_version/)、摘要计算、重试和日志 |
| [`src/models/`](../../packages/lib/src/models/) | 请求响应模型、文件条目、同步计划和结果所用类型 |
| [`src/progress.rs`](../../packages/lib/src/progress.rs) | 库与宿主之间的传输进度接口 |

### 公开 API 与迁移

[`lib.rs`](../../packages/lib/src/lib.rs) 定义公开导入路径。客户端、账号配置、常用错误、条目和冲突策略从 `cloud139` 根导入。业务失败按 `ClientError::kind()` 分类，使用 `detail()` 读取路径等详情，`retries()` 记录重试次数。结果未确认时须先核实已提交的写入，不能仅凭 `is_transient()` 重发。业务类型从下表的模块导入。文件操作仍由 `PersonalDrive` 提供。

| 导入路径 | 类型 |
| --- | --- |
| `cloud139` | `Cloud139`、`Cloud139Builder`、`PersonalDrive`、`Config`、`ConfigStore`、`ConfigSnapshot`、`FileVersionCache`、`ClientError`、`ClientErrorKind`、`ClientErrorDetail`、`ConfigError`、`StorageQuota`、`Entry`、`EntryRef`、`EntryKind`、`RenameResult`、`Thumbnails`、`ConflictPolicy` |
| `cloud139::execution` | `Event`、`Step`、`Receipt`、`BatchOperation`、`BatchTask`、`BatchItem`、`BatchItemResult` |
| `cloud139::error` | `ApiError`、`ConfigParseError` |
| `cloud139::list` | `ListOptions`、`ListOrder`、`ListPage`、`ListResult`、`ListPages`、`ListPagesOptions`、`ThumbnailMode` |
| `cloud139::search` | `SearchOptions`、`SearchEntry`、`SearchPage` |
| `cloud139::upload` | `UploadOptions`、`UploadConflict`、`RemoteFileVersion`、`UploadedFile`、`UploadFailure`、`UploadIncomplete` |
| `cloud139::download` | `DownloadOptions`、`DownloadConflict`、`FileIdentity`、`FileVersion`、`OpenFileOptions`、`OpenedFile`、`ByteRange`、`ContentRange` |
| `cloud139::remove` | `RemoveOptions`、`PendingRemoval` |
| `cloud139::sync` | `SyncEndpoint`、`SyncRequest`、`SyncOptions`、`SyncPlanOptions`、`SyncPlan`、`SyncAction`、`SyncTarget`、`ChangeKind`、`SyncOutcome`、`SyncChange`、`SyncOperation`、`SyncFailure` |
| `cloud139::trash` | `TrashListOptions`、`TrashEntry`、`TrashPage` |

以下变更需要在升级主版本时修改调用方。旧方法和旧导入路径均不保留别名。

| 旧调用 | 新调用与返回值 |
| --- | --- |
| `ClientError::Context`、`ClientError::Retried` 嵌套匹配 | 用 `error.kind()` 分支，用 `error.detail()`、`error.contexts()` 和 `error.retries()` 读取详情 |
| `DownloadOptions::to_path(p)` | `DownloadOptions::default().with_exact_path(p)`，始终追加源名称用 `with_directory(p)`，自动判断用 `with_local_path(p)` |
| 普通下载覆盖同名文件 | 下载默认拒绝覆盖。显式选择 `DownloadConflict::Overwrite` 或提供 `ReplaceIfUnchanged` 版本 |
| `RemoveOptions::recursive()`、下载 `with_recursive()` | 选项从 `default()` 构造，统一使用 `with_recursive(true)` |
| `upload_stream` 返回 `()` | 返回 `UploadedFile`。复用 `id` 读取文件，`path` 缺失时不能假定沿用请求路径 |
| `SyncOutcome::Summary`、`SyncOutcome::Report` | 直接读取 `SyncOutcome` 的计数、失败及路径明细，用 `SyncPlanOptions::default().with_path_details(true)` 请求执行明细 |
| `SyncPlan::actions()` | `raw_actions()` 查看原始差异，确认页使用 `preview_actions()` 或 `preview_report()` |
| `copy`、`move_entries` | `cp`、`mv`，源参数仍为 `&[EntryRef<'_>]` |
| `copy_with_options`、`move_entries_with_options` | `cp_with_options`、`mv_with_options`，最后一个参数为 `ConflictPolicy` |
| `entry_ref.resolve_id(drive)` | `drive.resolve_id(entry_ref)` |
| `upload_with_destination`、`download_with_destination` | `upload_with_options`、`download_with_options`，与 `upload`、`download` 一样分别返回实际云端路径 `String` 和本地路径 `PathBuf` |
| `mkdir_all_with_status` | `mkdir_all`，仅本次新建目标目录时返回 `true` |
| `rename`、`rename_with_options` 返回 `bool` | 两者均返回 `RenameResult`。用 `changed` 判断是否提交了改名请求，用 `entry` 读取实际名称和路径 |

用 `ConflictPolicy::Reject` 替换默认的 `ConflictOptions`，用 `ConflictPolicy::AllowFileConflict` 允许同名普通文件提交。后者不保证覆盖，涉及目录的同名冲突仍会报错。`rename_with_options` 和 `upload_stream` 直接接收该枚举，路径上传通过 `UploadOptions::with_conflict` 接收此枚举或 `UploadConflict`。单文件条件替换用上传或下载策略的 `ReplaceIfUnchanged`，分别核对云端版本和本地版本。只关心成功与否的调用方可以用 `.await?;` 忽略返回值。

### 交互模式相关的库调用

- 配置只读时用 `ConfigStore::load`。编辑已有配置时用 `load_snapshot` 读取，修改 `snapshot.config` 后调用 `save_if_unchanged(&snapshot)`。遇到 `ConfigError::Changed` 时重新读取并核对修改。首次创建用 `create`，明确允许覆盖时用 `overwrite`，续期写回用 `refresh_if_due`。
- 同一账号下同时保存路径和 ID。可传入带路径的 `&Entry`，也可构造 `EntryRef::Located { path, id }`。仅传 ID 也可操作。已有路径时一并提供可省去父目录查询。
- 个人云通过 `/file/get` 查单项，`/file/batchGet` 查询同一层的多个 ID。读取 `data.batchFileResults[].srcFile` 并按 `fileId` 匹配，沿 `parentFileId` 还原完整路径。仅在单次调用内复用共同祖先。响应缺项、重复、失败或父链异常时停止，不回退到全盘扫描。
- 普通列表从 `/file/search` 获取直属条目和 `totalCount`，收齐目标页即停止。连续翻页使用 `/file/list`。递归列表用 `/file/search` 的递归游标收集所有后代，按父目录 ID 构建完整路径并检查归属。同一游标上，`next_page()` 读取下一页条目，`next_page_with_info()` 读取带可选路径和 `has_more` 的下一页，不额外统计总数。两者都会推进游标，每页选用一种。
- `rename` 和 `rename_with_options` 返回 `RenameResult`。用 `changed` 判断是否发起请求，`entry.name` 和 `entry.path` 表示服务端实际落点。
- `UploadOptions.conflict` 使用 `UploadConflict`，原来直接赋值的调用方可改用 `with_conflict`。选项持有替换所需的版本，复用时显式克隆。
- 需要在写入前持久化意图时用 `client.clone().with_managed_execution(callback)`。返回的客户端及其后续克隆使用受管执行规则。恢复已提交的批量任务时，使用原任务 ID、来源 ID 列表和操作类型构造 `BatchTask::new`，调用 `PersonalDrive::wait_batch` 只读查询，按来源 ID 核对逐项结果。交互队列独立维护持久化格式。
- 离线测试在开发依赖中启用 `test-support`，用 `TestEndpoint::loopback` 绑定本机回环服务。生产构建无需开启此特性。
- 对可信本地文件系统，可用 `FileVersionCache::default()` 创建有界内存缓存，用 `cache.read(&path).await?` 取得文件版本。向 `UploadOptions::with_version_cache(cache.clone())` 传入同一缓存可减少上传前的重复读取。默认上传仍重新计算摘要。需要独立校验时使用 `FileVersion::read`。

### 内部实现

- 调用方用 crate 根的 `Cloud139` 管理账号配置、HTTP 连接池和进度工厂，通过 `client.personal()` 取得借用客户端的 `PersonalDrive` 访问个人云文件和同步操作，通过 `auth` 和 `sync` 使用认证和同步类型。传输进度类型位于 `progress`。协议、请求模型和路径工具的实现位于内部模块。
- Token 登录和扫码登录共用[凭据校验](../../packages/lib/src/client/auth/login.rs)。解析个人云地址后只请求根目录第一页，每页 10 条，与普通列表共用条目转换和名称校验。
- `Cloud139::quota` 通过 `client::api::quota` 查询账号统一云空间。客户端及其克隆共享按需获取的用户域标识，每次调用重新读取容量。上传和同步不会自动查询容量。
- [`Entry`、`EntryKind` 和 `EntryRef`](../../packages/lib/src/models/entry.rs) 描述个人云条目、类型和定位方式。路径字符串默认按路径处理，原始 ID 显式包为 `EntryRef::Id`，传入 `&Entry` 时保留已知路径与 ID。[`resolve_id`](../../packages/lib/src/instance/entry.rs) 只对非根路径发起查询。普通列表按非根目录 ID 查询时 `ListResult.path` 为 `None`。搜索和回收站分别返回 `SearchEntry`、`TrashEntry`。
- [条目解析](../../packages/lib/src/services/entry.rs) 复用路径查找。打开文件、获取直链、非递归文件下载和普通列表使用 ID 时跳过路径查找。元数据、递归操作、搜索范围及文件变更使用路径，`EntryRef::Located` 同时校验预期 ID。只提供 ID 时按需补全路径，或用 `locate_entry` 单独获取路径。两者均[逐层查询父目录](../../packages/lib/src/client/api/personal/lookup.rs)，最多 256 层、100000 个唯一条目。
- 文件查找、列表和下载链接位于 `client::api::personal`，上传请求位于 `client::api::upload`。[`client::api::search`](search.md) 通过独立的搜索路由查询名称，指定目录时复用个人云路径解析。客户端及其同步计划共享普通请求和上传分片的两个连接池，分片使用独立的传输活动超时。
- [目录操作](../../packages/lib/src/services/directory.rs) 负责解析、创建、复核和遍历云端目录。云端复制与移动共用 [transfer](../../packages/lib/src/services/transfer.rs)，与重命名、上传共用[同名冲突规则](../../packages/lib/src/services/conflict.rs)。
- [上传](../../packages/lib/src/services/upload/)和[下载](../../packages/lib/src/services/download/)分别由各自的 `mod.rs` 分发。`directory.rs` 处理目录，`stream.rs` 处理流式接口，`transfer.rs` 处理上传分片或下载落盘。同步复用这些传输实现。
- 目录上传和同步共用[本地遍历](../../packages/lib/src/services/local_scan.rs)。仅同步到本地时由 [sync/local.rs](../../packages/lib/src/services/sync/local.rs) 保留目标快照，用于冲突检查和删除前复核。同步执行始终使用计划中的云端扫描记录。
- 同步由 `services::sync::plan` 校验方向、并发和排除规则。界面通过 `PersonalDrive::plan_sync` 生成 `SyncPlan`，用 `transfer_totals()` 获取计划传输量，调用 `preview_actions()` 逐项查看或用 `preview_report()` 生成文件和目录明细。原始差异 `raw_actions()` 可含因冲突取消的动作。预览和执行共用 `SyncOutcome`，路径明细开关只控制记录，调用方应检查 `is_success()`、`failures` 和 `unexecuted`。两种预览都会隐藏因冲突而取消的清理操作。确认后可调用同一计划的 `execute()`，无需再次扫描。原请求启用了 `dry_run` 时，执行也只返回预览。文件替换与清理的行为见[替换与清理](../cli.md#替换与清理)，重试策略见[目录操作实现与验证](directory-operations.md#同步与清理)。
