# 交互模式 M1 验收记录

当前验证环境为 Windows x64、Rust 1.97.1（MSVC）。终端用例通过 Microsoft tui-test 0.1.2 驱动本轮构建的 `cloud139`，云端、扫码和续期使用回环 HTTP 夹具。没有读取真实账号、访问真实云盘或发布软件包。

## 运行方式

正常构建使用 `cargo build --locked -p cloud139-cli`。在终端执行 `cloud139` 或 `cloud139 interactive -c PATH`。非交互环境可用 `cloud139 interactive --server -c PATH`，等服务就绪后在另一个终端使用它输出的连接命令。连接令牌可访问服务主机上的文件和个人云，输出不要写入日志。跨机应保留回环监听，通过 [SSH 端口转发](interactive-prd.md#3-客户端与后台服务) 连接。

终端退出不停止服务，前台服务可在其自己的终端按 Ctrl+C 退出。Windows 使用用户本地应用数据目录下的 `cloud139`，Unix 优先使用用户状态目录，按配置路径摘要分区。发现记录位于 `run`，SQLite 队列位于 `state`。不要复制正在运行的服务的发现记录或仅复制未合并 WAL 的数据库主文件。

## 开发检查

Windows 本机运行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked`、`cargo doc --workspace --no-deps --locked` 和 `cargo test --workspace --locked --no-fail-fast`。全部命令通过，工作区测试 724 项通过，0 失败，0 忽略。Clippy 未报告代码问题。Cargo 在沙箱中将增量缓存的硬链接回退为复制，工作区文档构建提示库和可执行文件同名，分别查看各包文档时建议用 `-p` 选择包。另在新增未知落点用例后复验了交互包和 CLI 入口，定向结果不累加到上述数量。

- T01–T04 和 T19 覆盖配置路径选择、并发首次保存、令牌续期、分页失败重试与原有命令输出。配置存储 28 项、原子读写 4 项、凭据续期 12 项、列表分页 8 项定向测试通过。
- T05–T18 的 [CLI 入口测试](../../../packages/cli/tests/interactive_entry_test.rs)、[连接测试](../../../packages/interactive/src/client/tests.rs)和[服务端测试](../../../packages/interactive/src/server/tests.rs)覆盖回环连接、过期令牌、认证超时、损坏配置、重复与迟到快照、修订号跳号和仅按原请求号核查。两个自动客户端能等待显式服务发布新记录。未实测 Rust 1.88、跨平台权限拒绝、慢客户端积压与双终端扫码竞争。
- T20–T24 和 T31–T39 的界面回归在 Ratatui 测试后端和回环 HTTP 夹具上共通过 18 项。Windows ConPTY 终端测试通过 13 项、跳过 1 项。Node 辅助脚本 16 项通过。尚缺独立终端的完整写入与恢复流程。
- T25–T30 和 T32 的 [SQLite 测试](../../../packages/interactive/src/store/tests.rs) 5 项、[队列操作](../../../packages/interactive/src/queue/control_tests.rs)及[执行回归](../../../packages/interactive/src/queue/tests.rs)合计 9 项通过。包括迁移前备份已提交的 WAL、迁移失败回滚、损坏或版本过高时拒绝运行、磁盘满和提交失败时阻止后续写入。
- T40–T44 已接入周期规则、单向内容基线和冲突处理。尚缺规则成环、目标重叠、多周期休眠、基线提交失败的独立终端验证。同步测试只用临时目录和虚构账号。

## 验收证据

勾选情况见[任务表](tasks.md)。下列证据仅覆盖写出的条件。Rust 测试可以单独按表中标识过滤，终端用例及隔离步骤见[交互测试矩阵](../../../.agents/skills/cloud139-e2e-test/references/interactive.md)。

| 场景 | 已有证据 | 仍需验证 |
| --- | --- | --- |
| A01 入口 | [CLI 黑盒](../../../packages/cli/tests/interactive_entry_test.rs)检查零参数、缺少子命令、帮助、参数互斥、令牌脱敏、退出码和无日志副作用。Windows 终端验证零参数及显式连接 | macOS、Linux 终端 |
| A02 登录 | [配置存储测试](../../../packages/lib/src/config/store/tests.rs)覆盖续期、外部修改、锁忙和失败保留。虚构账号验证续期写回及换号隔离 | 真实扫码、稳定身份和失效码，扫码期间双会话及换号故障注入 |
| A03 浏览和下载 | [界面测试](../../../packages/interactive/src/tui/tests/)覆盖选择、刷新失败、旧响应及模拟下载。确认后核对服务主机文件内容和客户端同名文件，取消时无正文请求 | 不同主机和多平台的路径映射 |
| A04 拖入 | Windows ConPTY 注入两条带引号的中文路径，另测选择器取消、远程拖入拒绝和模拟上传内容。Windows 跳过 Unix 成组粘贴事件用例 | 文件管理器真实拖入、SSH、tmux 和终端差异 |
| A05 文件安全 | [执行器](../../../packages/interactive/src/queue/execute.rs)在写入时核对目标，库回调在意图未保存时阻止继续执行。界面验证目录回收范围和默认取消，用另一会话的完成快照验证缓存失效 | 文件替换竞争、容量耗尽与真实云端条件替换 |
| A06 队列 | [队列测试](../../../packages/interactive/src/queue/tests.rs)验证重复提交、历史请求查询和账号隔离。批次暂停、取消优先、等待排序、失败重试、父子依赖和 30 天清理均有回归 | 在途混合批次长时间暂停、恢复和公平性 |
| A07 后台 | [实例锁](../../../packages/interactive/src/server/discovery.rs)检查独占和过期记录，服务端测试断开全部客户端后再接入 | 实机关闭终端、SSH 断开及作业对象行为 |
| A08 同步 | `sync_uses_content_baselines_and_preserves_independent_target_changes` 检查首次相同、同大小改写、目标独立改变、暂停恢复、冲突预览和本地根消失 | 跨主机挂载变化、休眠多周期、长期运行及两个方向各自独立规则的全流程 |
| A09 回收站 | `trash_dispatches_one_hundred_and_one_with_partial_result_evidence` 用模拟接口验证分批及部分失败 | 真实还原后的落点。永久删除限离线验证 |
| A10 终端 | Windows 终端验证缩放、正常退出与 Ctrl+C，Ratatui 测试后端检查多种尺寸、颜色和焦点 | 三平台终端异常退出后的实际模式 |
| A11 无头启动 | [TCP 测试](../../../packages/interactive/src/server/tests.rs)和正式二进制覆盖动态端口、配置互斥、错误令牌和重启换令牌。独立空配置启动未创建账号文件 | 三平台的监听权限与异常终止 |
| A12 远程 | 显式连接通过回环端口测试，缺失或错误认证不获业务数据。配置文件、状态目录、日志及路径别名由服务端保护 | 两台独立主机、加密专网和 SSH 转发 |
| A13 分页 | 终端键鼠验证 100 → 200 → 230。[分页器测试](../../../packages/lib/tests/list_thumbnails_test.rs)检查失败重试和取消，[服务端测试](../../../packages/interactive/src/server/tests.rs)检查重复请求只读缓存 | 真实目录总数可靠性，未验证时仅显示加载量 |
| A14 结果核查 | `recovery_never_reissues_interrupted_write` 验证重启核查只读。[界面测试](../../../packages/interactive/src/tui/tests/recovery.rs)核对查看目标、查询、结束跟踪和未知落点 | 真实服务端回执丢失、查询超时、秒传及批量部分成功的证据边界 |
| A15 并行任务数 | 双会话验证 5 → 16 → 1。[并发下载](../../../packages/interactive/src/tui/tests/concurrency.rs)拦住回环正文流，核对降限时保留 16 个在途请求，降到上限以下才补位，重启后仍为 1 | 运行中调低上限时对真实混合传输的并发采样 |

## 性能与安装

使用 Windows ConPTY 100×30、Node.js 24.14.0 和[短时测量脚本](../../../.agents/skills/cloud139-e2e-test/scripts/tui/performance.mjs)的 `--with-downloads` 模式。模拟目录 10,000 项，每次列表请求延迟 1,000 ms。单次启动至控件可操作为 257.2 ms，首条目录数据出现为 1,271.4 ms。随后通过界面提交五个下载任务，在五条回环正文请求同时在途时测量操作延迟。

| 测量 | 结果 |
| --- | --- |
| 100 次勾选与取消，等待标记出现或消失，含终端驱动开销 | P50 78.1 ms，P95 79.3 ms，最大 79.6 ms |
| 本地操作新增目录请求 | 0 次 |
| 五个下载在途时追加第二页 | 1,077.2 ms |
| 释放正文流后逐文件比对 | 5 个文件内容全部一致 |

本次短时采样达到首个可操作画面和输入 P95 目标。没有进行 24 小时资源趋势、任务丢失率和重复提交率测量，T48 保留未通过。

按库、交互库、CLI 顺序生成归档。独立下游工程编译仓库示例并通过两项异步接口测试，交互库归档检查通过。试装的 `cloud139 6.0.0` 可查看根帮助和 `interactive --help`。三包 `cargo publish --dry-run --locked` 均通过，全程未上传。

## 实现与验收边界

- 版本仍为仓库当前的 `6.0.0`。按 SDD 6.1 调整公开库签名后，`ListResult.total` 改为 `Option<i32>`，`ListPages::next_page()` 返回 `Option<ListResult>`。下游库用户需要迁移。同主版本语义兼容检查可能拒绝这些改动，发布前需处理主版本号，现有 6.0.0 不能重复发布。
- 服务端使用有界的长度前缀 JSON 帧，大消息分块后组装，单条完整消息限 32 MiB。客户端按会话修订号接收状态快照和单播响应。服务每 350 ms 检查状态变化，空闲时约每 5 秒发一次心跳，客户端连续 20 秒没收到完整更新时重连。连接中断或修订号跳号后重新认证，未确认的修改只按原请求号查询。
- 队列使用 SQLite 短事务和互斥锁。交互同步单独生成带证据的逐项计划，复用库的传输、替换与批量操作。一次性 CLI 仍使用原来的同步入口。没有采用设计稿中的独立数据库线程和按页读取预览协议。
- 当前只支持 `personal_new`。不开放清空回收站、自动删除同步目标、双向同步、开机自启或跨进程分片续传。
- 未完成 V01–V05 的跨平台、跨机或真实云盘实测，未完成 T48 的 24 小时稳定性验收。V06 属于后续能力盘点。以上项目不计通过。
