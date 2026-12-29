# 离线回归和故障用例

使用虚构凭据、临时配置和只监听回环地址的 mock。运行前审查所选测试的请求目标。需要网络获取依赖时单独处理，缓存就绪后给 Cargo 加 `--locked --offline`。此选项只控制 Cargo 下载，测试的网络访问需另行隔离。若使用代理限制外连，在测试进程中将 HTTP、HTTPS 和 ALL_PROXY 指向不可用的回环端口，只让 localhost、127.0.0.1、::1 直连。

缓存就绪后，用 `cargo test --workspace --locked --offline` 跑全量 Rust 回归，包含等待真实 90 秒空闲超时的本地 mock 用例。另运行下方的 Node.js 脚本测试和 13.23 的终端检查。定向回归可把用例表中的测试名作为 Cargo 过滤条件。仅报告实际运行并命中相关断言的用例。

手动执行离线 CLI 用例时，通过[统一日志运行器](real-run.md#日志收集与分析)采集日志。运行器始终传入独立的 `--config`。需要省略该参数的用例 1.4 和 clean 恢复用例由 Cargo 或离线终端测试直接启动 CLI 子进程，测试夹具负责隔离配置和输出。

```bash
cargo test --locked --offline -p cloud139-cli --test clean_test
cargo test --locked --offline -p cloud139-interactive --lib paths::clean
node --test --test-name-pattern='CLEAN[.]' .agents/skills/cloud139-e2e-test/scripts/tui/offline.test.mjs
cargo test --locked --offline -p cloud139-cli --test commands_test
cargo test --locked --offline --workspace search
cargo test --locked --offline -p cloud139-cli --test directory_operations_test
cargo test --locked --offline -p cloud139-cli --test storage_support_test
cargo test --locked --offline -p cloud139-cli --test directory_operations_test boundaries::
cargo test --locked --offline -p cloud139-cli --test directory_operations_test ndjson_sync_limits
cargo test --locked --offline -p cloud139 --lib services::upload::transfer::tests
node --test .agents/skills/cloud139-e2e-test/scripts/*.test.mjs
cargo test --locked --offline -p cloud139-cli --test sync_retry_test
cargo test --locked --offline -p cloud139-cli --test log_file_test
cargo test --locked --offline -p cloud139 --lib api_path_paging_test
cargo test --locked --offline -p cloud139 --lib pagination_cursor_guard_test
cargo test --locked --offline -p cloud139 --lib download_dir_paging_test
cargo test --locked --offline -p cloud139 --test open_file_test
cargo test --locked --offline -p cloud139 --lib personal_pc_test
cargo test --locked --offline -p cloud139 --test sync_executor_test
cargo test --locked --offline -p cloud139 --lib stability::
cargo test --locked --offline -p cloud139-cli --test directory_operations_test sync_stability
```

## 控制台输出分流

先跑 `cargo test --locked --offline -p cloud139-cli --bin cloud139 presentation::` 核对渲染，再用回环 mock 验证两个流独立判定终端的行为。给伪终端明确设置行列数，运行时持续读取，避免缓冲区写满。不要合并两个流。先检查原始控制序列，再去除样式核对可见文字和列宽。搜索路由、扫码等固定端点须替换为本地端点，无法替换时只跑对应的离线测试，命令级场景记为未运行。

| stdout | stderr | 核对要点 |
| --- | --- | --- |
| 终端 | 终端 | 按 13.23 核对传输框在 stderr 原位刷新，清除后 stdout 保留实际落点和统计。 |
| 终端 | 管道 | `ls` 显示目录和名称列，`search` 显示完整云端路径。宽度足够时有框。诊断无颜色和图标，无传输框或原生进度。 |
| 管道 | 终端 | `ls`、`search` 只写数据行，操作摘要无装饰。慢命令仍可在 stderr 显示进度，错误和提示保留终端样式。 |
| 管道 | 管道 | 无 ANSI、装饰图标、边框和进度。默认不显示一般过程日志。将 `-v debug` 放在子命令前，仅 stderr 和文件日志出现调试信息。 |

分别设置 `NO_COLOR=1`、`NO_EMOJI=1`，前者关闭配色，后者移除装饰图标及相邻空格，保留方向箭头和目录尾部的 `/`。JSON、NDJSON 即使连接终端也不显示传输框或原生进度。`rm` 的询问和 `login qrcode` 的扫码指引仍走 stderr。

## 业务错误和提示

执行 `cargo test --offline --locked -p cloud139-cli --test directory_operations_test diagnostics::`，检查缺失的源、目标和首个父目录，多源操作只点明失败项。文件与目录冲突时核对具体阻塞路径，已加 `--force` 和涉及目录的冲突均不提示该选项。检查下载落点和列表导出失败时的本地路径及原因。

在本地 mock 的伪终端执行 `mkdir /missing/child`。stderr 依次显示 `❌ 错误  远程父目录 /missing 不存在` 与 `💡 提示  使用 -p 自动创建缺失的父目录`。去除 ANSI 后按显示列宽检查两行正文都从第 10 列开始。`NO_COLOR=1` 保留图标。`NO_EMOJI=1`、stderr 重定向或结构化模式下正文从第 7 列开始。此例 JSON 的 stdout 为空，NDJSON 仅保留命令生命周期事件，退出码为 1。用 `diagnostic_labels_and_body_columns_align` 一并核对“⚠️ 警告”的对齐。文件日志将错误、提示和警告正文替换为通用说明，不含凭据。

## 删除确认

运行 `cargo test --locked --offline -p cloud139-cli --bin cloud139 console_confirmation`，核对独立 Shift 事件和紧随其后的按键。Windows ConPTY 下用本地 mock 实际按 Shift + Y，单独按住 Shift 时仍等待输入，收到 Y 后才确认。Shift + N 或回车取消，Shift 后按 Ctrl+C 退出 130，取消和中断均无回收请求。单发字符 `Y` 或通过管道输入不能替代组合键检查。

用 `client_operations_test` 中的 `copy_` 用例核对任务提交一次、查询瞬时失败重试、进度满仍等待终态、缺少任务 ID 和超时返回错误。用 `trash_test` 核对还原和永久删除都等待全批成功。用 `rm_resolves_once_before_confirmation_and_only_trashes_on_approval` 检查每次只解析一次路径，管道按整行匹配，`-y` 与 `--yes` 跳过询问。用 `cli_delete_checks_directory_before_confirmation_and_cancels_on_eof` 验证缺少 `-r` 的目录和不存在的目标在询问前报错，EOF 取消不回收。用 `prepared_removal_keeps_the_confirmed_id_when_the_path_is_reused` 验证同名替换后只提交原 ID。用 `invalid_command_arguments_are_rejected_before_token_refresh` 检查根别名在续期和询问前被拒绝。

在本地 mock 中用伪终端连接 stdin、stderr，设置 28、48、80 列。看到 `[y/N]` 就发送 `y` 或 `Y`，不发回车。检查目录路径后以灰色显示“· 包含全部子目录和文件”，空间不足时整段提示换行并与路径左对齐。核对长路径换行、确认框全部擦除后才打印成功、仅一次回收请求。单发 `n`、回车均取消，Ctrl+C 退出码 130，三者均不请求回收。取消时检查终端显示“🚫 已取消删除”，重定向 stderr 后取消行只显示“已取消删除”。检查终端恢复正常输入和回显。`NO_EMOJI=1` 隐藏图标，`NO_COLOR=1` 关闭配色。

用管道向 `rm -r /资料` 输入 `n`，保持 stderr 连接终端，检查单行提示 `🗑️ 确认将 /资料 及其全部内容 移入回收站？ [y/N]`。文件提示省略“及其全部内容”。再用 24 列终端检查单键取消。两种布局下 `NO_COLOR=1` 保留图标，`NO_EMOJI=1` 隐藏图标且行首不留空格。重定向 stderr 或使用 JSON、NDJSON 时确认提示均从“确认将”开始。结构化模式取消时只在 stdout 的结果中报告 `cancelled`，stderr 不追加“已取消删除”。

## 账号容量

终端布局测试覆盖 12、15、20、28、48、80、120 列。有框时核对「🧑 mock-user」位于框内首行，设置 `NO_EMOJI=1` 时只显示 `mock-user`，下一行显示进度条或「使用率  不可用」。过长的中文用户名截断并加省略号，控制字符转义，缺少用户名时不留空行。无框时不显示用户名，用已使用 768 GB 的样例核对 15 列首行显示“☁️ 已使用768GB”，12 列首行只显示“已使用768GB”。核对进度条实心部分为 37.50%，下方左侧为 `已使用768GB`，右侧为 `总量2TB`，窄屏分行。重定向时依次输出 `已使用768GB`、`总量2TB`、`使用率  37.50%` 三行纯文本。非零容量舍入为零时显示 `<0.01GB`。接近空闲或满额时核对 `<0.01%`、`>99.99%`，与实际空闲的 `0.00%`、已满的 `100.00%` 区分。总容量为零时显示“使用率  不可用”，无百分比和容量条。JSON、NDJSON 保留三个字节字段和相应事件。

**13.27** 运行 `cargo test --workspace --locked --offline quota` 和 `cargo test --locked --offline -p cloud139-cli --test storage_support_test`。库内 HTTP mock 检查签名、克隆共享用户域标识、逐次读取容量、业务码和失败后重查，拒绝缺失、越界及换算溢出的容量。CLI 检查总量为 1 TB 时显示 `1024GB`，超过 1 TB 时切换为 TB（如 `1.5TB`），已使用容量始终为 GB。检查小数精度、零总量、JSON 字节数、帮助、额外路径参数返回 2、配置失败时 NDJSON 仅输出开始和失败结束事件，并在续期前拒绝非个人云。成功命令的三种格式见[真实用例 1.8](real-run.md)。

## 结构化输出

`--format` 是全局参数，默认 `text`。命令执行时，`json` 将最终结果写为一行，`ndjson` 将事件逐行写入 stdout，两种格式的日志均走 stderr。参数解析、帮助和版本输出由 CLI 参数解析器处理。事件字段见[标准输出格式](../../../../docs/logging.md#标准输出格式)。

```bash
cargo test --locked --offline -p cloud139-cli --test commands_test
cargo test --locked --offline -p cloud139-cli --test directory_operations_test ndjson_
cargo test --locked --offline -p cloud139-cli --test directory_operations_test structured_formats
cargo test --locked --offline -p cloud139-cli --test directory_operations_test json_transfer_commands
cargo test --locked --offline -p cloud139-cli --test log_file_test
cargo test --locked --offline -p cloud139 --test client_progress_test
```

命令输出和传输事件的断言见 [commands_test](../../../../packages/cli/tests/commands_test.rs) 和 [structured_output](../../../../packages/cli/tests/directory_operations/structured_output.rs)。

| 用例 | 命令和断言 |
| --- | --- |
| 13.16 | `commands_test` 核对全局 `--format` 放在子命令前后。帮助和版本保持文本，非法格式和缺参返回 2，诊断走 stderr。用 `sync_scan_and_pagination_errors_have_distinct_exit_codes` 核对分页和同步参数错误返回 2、`invalid_arguments`。用 `rejected_root_paths_keep_the_command_error_and_skip_confirmation` 核对 `rm` 与 `download --get-url` 拒绝根路径别名时返回 1、`command_failed`，stderr 指明路径且不询问。以上 NDJSON 都只含开始和结束事件。 |
| 13.17 | `ls` 核对默认输出与显式 `text` 一致。分页 JSON 为单行对象，递归 JSON 为单行数组，NDJSON 分别为目录、条目和命令生命周期事件。JSON 与 `-o` 核对 `items[].path`，NDJSON 核对 `entry.path`，覆盖根目录下的文件和目录及子目录下带空格的 UTF-8 文件名。另核对分页字段、空目录、修改时间、缺失字段和签名地址。 |
| 13.18 | `cp`、`mv`、`mkdir`、`rename`、`rm` 核对 JSON 和 NDJSON 的业务状态与关键字段。`mkdir` 成功时无论是否新建都返回 `directory_ready` 和 `path`。`rm` 的提示只在 stderr，取消和成功回收分别返回 `cancelled`、`trashed` 和目标路径，退出码均为 0。失败的 `login` 核对退出码、配置原字节和 stdout、stderr 无虚构 Token。用 `rename_unchanged_checks_source_and_never_submits_an_update` 核对同名重命名仍检查源存在，结果为 `unchanged` 且没有更新请求。成功的 `login` 见[离线用例 1.7](#配置和认证)。 |
| 13.19 | `upload`、`download` 核对单文件 JSON 结果、落盘内容和目录 NDJSON 逐文件事件。不同文件使用不同 `transfer_id`，同一文件的事件使用相同 ID。核对服务器确认字节、秒传计数为零、未知下载大小为 `null`。 |
| 13.19a | `log_file_test` 核对 `download --get-url /movie.bin` 默认只输出一行 CDN 直链。JSON 返回 `status=url_resolved` 和 `url`，NDJSON 只含开始、结果和结束事件。无内容请求、下载文件或日志签名。目录返回 1。用 `storage_support_test` 确认与 `-r`、`--overwrite` 或本地路径同时使用返回 2，根路径及非法名称返回 1，均在续期前拒绝。用 `open_file_test` 核对 SDK 的 `download_url` 路径规范化、普通地址回退和错误。 |
| 13.20 | `sync` 核对预览有计划且无传输和写请求，目录变更为 `create_directory` 或 `delete_directory`。核对替换目录时预览列出回收子项，`deleted`、`deletedDirs`、`replacedDirs` 与路径明细开关无关，子目录身份变化时 `failures[].kind` 为 `entry_changed`，执行有传输和实际变更，校验跳过的文件没有传输事件。下载收到半包后重试保留 `transfer_id`、递增 `attempt` 并重置计数和计时。另一文件业务失败时保留已成功的变更和待清理文件。NDJSON 只输出一次 `result`，其中包含成功变更和失败明细（相对路径、业务分类 `kind`、原因和重试次数），紧接着输出退出码为 1 的 `command_finished`。 |
| 13.21 | `ndjson_flushes_upload_progress_before_caller_timeout` 让 mock 收完分片但暂缓响应，从尚在运行的子进程读取完整事件。核对一秒刷新、无变化时无重复快照、已处理与已确认字节、平均速度。模拟调用方终止并核对 stdout 中最后一个完整事件。 |
| 13.22 | `ndjson_reports_upload_idle_timeout_with_last_progress` 等待 CLI 自身的 90 秒分片空闲超时。核对失败的传输快照、`command_finished.error_code=timeout`、stderr 的 `phase=awaiting_response` 与字节字段，以及文件日志的请求体交付和超时事件。单独运行约需 90 秒。 |

用 `ls_renders_entries_and_writes_json_for_both_listing_modes` 核对 13.17 的文本和导出结果。普通和递归列表收到 `2026-01-10T11:00:00+08:00` 与无偏移的 139 旧格式 `2026-01-10 11:00:00` 时，文本均显示北京时间 `2026-01-10 11:00:00`，导出均为 UTC 的 `2026-01-10 03:00:00`。普通列表还要核对缺失的 `modified` 和 `size` 分别输出空字符串和 `0`，服务端返回的缩略图签名地址不出现在导出文件中。

用 `empty_directory_transfers_only_report_the_destination` 核对空目录上传和下载仅输出完成提示及实际目标，无文件数、大小和耗时。空文件仍保留「0 B」。用 `upload_failures_keep_each_path_and_its_own_hint` 检查全部失败时只列失败数，部分失败同时列出成功数和失败数。

普通和递归 `ls` 在管道中每行用制表符分隔大小、修改时间和完整路径。目录大小为 `-`，路径以 `/` 结尾。大小未知为 `?`，空文件为 `0 B`，缺失时间保留空字段。空目录无数据行。终端布局用 `presentation::format::table::tests` 核对分页、空目录、控制字符和窄屏。

`ls` 与 `search` 先写 `-o` 文件，再输出结果。用不存在的父目录模拟写入失败，核对退出 1，stderr 标明导出文件路径和原因。文本和 JSON 的 stdout 为空，NDJSON 只有开始和失败结束事件，无目录、搜索页或条目事件。成功时按解析后的 JSON 比对导出文件与 `--format json`，只有 stdout 要求单行。

核对 `text_transfers_report_actual_destinations_and_no_terminal_markup` 的自动改名、下载落点、文件数、字节数和错误去重。用 `recursive_download_replaces_completed_file_and_stops_at_failure` 确认默认拒绝覆盖且保留所有旧文件，`--overwrite` 只替换已下载完成的文件。用 `text_preview_names_deletion_target_on_both_sides` 确认双向预览中删除目标和未执行提示。普通操作的成功结果只占一行，包含操作对象，复制和移动分别显示“复制完成”和“移动完成”，结构化结果为 `status: completed`。用 `mkdir_reports_created_and_existing_directories` 核对“已创建目录”和“目录已存在”，包括多级目录、重复执行和根目录。改名成功显示“重命名完成”，同名时显示“名称相同，无需重命名”。用 `copy_partial_success_is_an_error_without_a_success_line` 核对部分成功时退出 1、stdout 为空且 stderr 带条目错误码。

通用 NDJSON 断言核对每行完整 JSON、换行终止、协议版本、命令名、生命周期事件唯一且顺序正确，以及事件退出码与进程一致。请求日志和 SDK 进度回调另有测试，见 13.15 及 `client_progress_test`。

## 13.28 搜索

- `cargo test --locked --offline --workspace search` 核对库的搜索路由和顶层响应、无范围字段的全盘查询、按目录 ID 搜索、分页闭区间、同名结果、UTC 时间及越界路径拒绝。全盘搜索只查一次路由和一次 `/SearchFile`，不列目录。缺少路由或目标不是目录时不搜索。
- `storage_support_test` 核对非个人云、纯空白关键词、非法路径、页码、每页上限和分页溢出，非法参数退出 2 且不触发续期。用 `commands_test` 的 `search_preflight_keeps_credentials_and_output_untouched` 核对无效页码的 NDJSON 结束事件，以及 `-o` 与 `--log-file` 冲突时退出 1，文件不创建。
- 用 `empty_search_distinguishes_out_of_range_page` 区分零命中和越过末页。总数大于零时显示“第 N 页为空，共 M 项”，管道仍无数据行。NDJSON 空页在生命周期事件之间只发 `search_page`，保留页码和总数。用 `search_reports_only_the_remote_directory` 核对缺失的远程搜索目录，诊断不回显关键词。
- 文本终端分别以 48、80、120 列检查边框、图标、完整路径及时间列收缩。时间表头为 `修改时间 (UTC+8)`，终端和管道均将 UTC 的 `2026-11-17 16:19:40` 显示为 `2026-11-18 00:19:40`，JSON 保留 UTC。零命中时终端显示“🔎 未找到匹配项”，设置 `NO_EMOJI=1` 后只显示“未找到匹配项”。管道不含表头、ANSI 或图标，零命中无数据行。JSON 和 NDJSON 的命令级成功输出见 2.11–2.13。

## 命令参数和存储类型

| 用例 | 覆盖与定位 |
| --- | --- |
| 非个人云（1.3） | [storage_support_test](../../../../packages/cli/tests/storage_support_test.rs) 验证 CLI 和库操作拒绝非 `personal_new`，在续期、传输和进度初始化之前失败。 |
| 13.6 | [storage_support_test](../../../../packages/cli/tests/storage_support_test.rs) 核对配置错误和续期前校验。缺少配置给出登录提示，手动指定的配置路径可见。语法错误只给出路径和安全的位置说明，不提示重新登录。CLI 缺少必需参数为 2。配置隔离、失败登录和并发写回见下节。 |

## 配置和认证

**1.7** 使用离线终端套件的 `1.7.json` 和 `1.7.ndjson`，用两份临时配置分别验证纯 Base64、带 Basic 前缀和结构化登录成功。核对退出 0、单行 JSON 或 NDJSON 开始、结果、结束事件，状态 saved，路径与配置一致，凭据和回环路由落盘，路由和根目录各一次，日志和输出无凭据。`1.4.rejected` 模拟根目录拒绝并验证原配置不变。扫码提示由 TUI-A02.qrcode 和虚构扫码会话验证，不接触真实账号。

- 运行 `cargo test --locked --offline -p cloud139 --lib client::auth::web`。用本地 mock 延迟扫码状态响应，核对首次查询 2 秒超时后沿用原二维码，每次重试最多等待 4 秒。收到已扫码状态只通知一次。直接收到确认时跳过扫码提示，在校验凭据前通知确认。连续 4 次超时应报告“查询扫码状态超时”，保留超时分类。取消、失效、限流和无效响应直接结束，重试不延长 5 分钟有效期。
- **Windows 路径展示**　运行 `cargo test --locked -p cloud139 --test display_path`，核对普通盘符路径隐藏 `\\?\`，UNC、设备、卷和特殊名称保留原样。用 `sync_shortens_windows_paths_only_in_text_output` 核对同步预览文本与 JSON。登录、下载和同步的文本输出使用简化路径，JSON 和 NDJSON 的路径字段保留原值。
- 运行 `cargo test --locked --offline -p cloud139-cli --bin cloud139 -- presentation::prompt::login presentation::output::login`，核对登录结果只含保存状态和配置路径。运行 `cargo test --locked --offline -p cloud139-interactive --test login_panel`，用虚构会话核对 90×32 整框、80×24 左右并排、45×24 紧凑布局及更小窗口报错。各布局保留扫码方式，不显示有效期和分享提醒。核对每行宽度、二维码四周留白、无颜色模式和结构化模式下的简洁提示。
- Windows 下用同一虚构会话分别核对传统 `conhost.exe` 窗口（新宋体）和 ConPTY 终端。开启颜色时，前者用 `▄` 的背景和前景分别绘制上下半格，纯色格也要覆盖，后者保留原来的空格、`█`、`▀`、`▄`。检查整框和并排布局均能解码为原始虚构地址，扫码提示不受配色影响。`NO_COLOR=1` 时两者均不输出配色序列。
- 用[离线终端套件](interactive.md)的 `TUI-A02.qrcode` 模拟扫码和手机确认。扫码后原地收起二维码，等待手机确认，确认后显示验证提示。成功时只输出一次配置路径，取消时保留原配置。耗时超过 180 毫秒的 Token 验证只在文本终端显示等待提示。检查文件日志中没有二维码、会话参数或凭据。用 `qr_login_rejects_redirected_stderr_without_network_or_writes` 验证 stderr 重定向时在发请求前失败。

用 `config_errors_never_print_toml_or_credentials` 验证损坏的配置仅输出定位信息和通用说明，标准输出和错误输出均不含原始凭据。库的 `parse_errors_omit_credentials_from_every_cause` 还会逐层检查错误链。

用 `cargo test --locked --offline -p cloud139-cli --bin cloud139 config` 跑配置相关测试。现有 [config_startup_test](../../../../packages/cli/src/tests/config_startup_test.rs) 验证独立配置路径、续期写回原路径、超时和并发续期。另用 `cargo test --locked --offline -p cloud139 --test config_atomic_test` 运行[原子写入测试](../../../../packages/lib/tests/config_atomic_test.rs)，验证并发保存和写入失败后的文件完整性。

- **1.4 读取配置**：显式 `--config` 只读取指定路径，缺失或无效时应报错。运行 [boundaries](../../../../packages/cli/tests/directory_operations/boundaries.rs) 的 `default_config_uses_working_directory_and_rejects_invalid_local_file`。省略配置参数时使用当前目录，损坏时返回 1。Unix 再以两个独立 mock 核对本地优先、损坏不回退、缺失才读取临时 HOME 的 `.config/cloud139/cloud139rc.toml`。Windows 另跑 `cargo test --locked --offline -p cloud139 --test config_test config_candidates` 核对候选路径逻辑，默认用户目录回退标为平台未运行。
- **1.4 登录保存**：运行 `cargo test --locked --offline -p cloud139-cli --bin cloud139 login -- --nocapture`。用临时路径和虚构配置核对首次创建用户配置、再次登录更新原文件、已有本地配置优先。无法确定用户目录或用户配置目录被普通文件占用时，核对警告和实际保存的当前目录路径。显式 `--config` 只写指定路径，更新已有配置遇锁时应报错，不得另存副本。
- **1.4 失败登录**：用临时用户目录，执行 `login --token '!invalid!'`。分别指定不存在的配置、已存在的虚构配置，退出码均为 1，前者仍不存在，后者字节不变。Token 解析失败的落盘行为用 CLI 子进程核对。有效格式 Token 被服务端拒绝时，由库的 `login_rejects_failed_root_listing` 和 CLI 的 `rejected_login_does_not_create_or_overwrite_config` 分别验证认证错误和持久化边界。完整登录链路见[真实用例](real-run.md)。
- **1.4 登录凭据格式**：`auth_test` 核对纯 Base64 和带 `Basic ` 前缀的输入生成相同配置，配置中的 `authorization` 为纯 Base64。`login_returns_resolved_config_after_root_listing` 用本地 mock 核对带前缀的输入在请求中只出现一个 `Basic ` 前缀。
- **1.4 续期响应**：成功响应需提供 `token` 和 `expiretime`。库的 `auth_refresh_test` 核对有效期来自响应，拒绝失败 HTTP 状态、非正或溢出的有效期。CLI 的 `startup_refresh_failures_keep_config_and_release_lock` 核对缺少所需字段时配置原字节不变，且释放配置锁。
- CLI 子进程使用独立 HOME、XDG_CONFIG_HOME 和 USERPROFILE。显式指定配置的用例沿用临时路径。平台目录无法可靠隔离时，可在库或配置层注入候选路径验证。

## 路径分页与故障

| 用例 | 覆盖与定位 |
| --- | --- |
| 13.1 | [directory_operations_test](../../../../packages/cli/tests/directory_operations_test.rs) 的 `root_mutations_are_rejected_for_personal_storage_without_network` 检查路径根别名；`server_root_id_alias_is_rejected_before_delete_or_rename` 检查服务端根 ID 与实际变更请求。[api_path_paging_test](../../../../packages/lib/src/tests/api_path_paging_test.rs) 核对库内路径查找拒绝根 ID 子项。 |
| 13.2 | `listing_validates_pagination_and_export_errors` 核对普通 `ls -p 0`、`ls -s 0` 返回 2，诊断与搜索一致且不带路径，续期和远程请求均为零，越过末页保留总数，递归忽略分页参数，导出父目录缺失时报错。`recursive_listing_limits_directory_depth` 和 `recursive_listing_limits_total_entries` 核对深度 256、总条目 100,000 时成功，分别增加 1 后返回 1 且无部分 JSON。`request_logs.test.mjs` 用虚构分页验证根目录查重和清理确认，同时核对回收结果归档、请求预算和峰值。`fixture_tool.test.mjs` 核对夹具内容、空目录、同长度文件的哈希差异和符号链接拒绝。 |
| 13.3 | [pagination_cursor_guard_test](../../../../packages/lib/src/tests/pagination_cursor_guard_test.rs) 与目录用例中的 `recursive_listing_collects_all_pages_empty_dirs_and_detects_cycles`、`ordinary_ls_rejects_cursor_cycles` 覆盖分页游标和目录循环。`failed_or_missing_listing_data_is_never_treated_as_empty` 核对失败或缺数据的列表。[列表请求测试](../../../../packages/lib/tests/list_thumbnails_test.rs) 的 `recursive_and_default_lists_skip_thumbnails_including_lookup` 核对默认列表、递归列表和路径查找均不请求缩略图。 |
| 13.4 | [remote_path_test](../../../../packages/lib/src/tests/remote_path_test.rs) 的 `normalizes_root_aliases_and_checks_names`，以及目录用例的 `malicious_names_and_local_kind_conflicts_fail_before_writes`、`symlinks_in_upload_and_download_are_rejected` 及大小写、Unicode 冲突用例。检查绝对路径、穿越、Windows 设备名、链接和类型冲突。记录平台条件，核对临时根外及受保护文件未被覆盖。 |
| 13.5 | 目录用例覆盖上传部分失败、批量条目失败、分页重试与断连、下载大小不符、失败列表和上传回执缺失。看 `upload_and_batch_errors_propagate_partial_failure`、`recursive_upload_retries_the_failed_page_without_replaying_writes` 和 `recursive_download_validates_listed_size_without_content_length`。确认已完成部分、重试范围和错误结果。用 `upload_failures_keep_each_path_and_its_own_hint` 核对本地源路径只在汇总行出现一次，每个失败文件各占一行，共同建议只出现一次，混合冲突分别提示。用 `directory_conflicts_never_suggest_force_even_when_already_supplied` 核对目录冲突只指出实际目标，不追加源路径或建议使用 `--force`。另跑 `directory_upload_continues_after_file_failure_but_stops_on_directory_failure`。文件失败后继续，stderr 汇总成功 2 个、失败 1 个。建目录失败后停止，不提交后续文件。两者退出码均为 1。 |
| 13.5a | `cargo test --locked --offline -p cloud139-cli --test directory_operations_test -- upload_uses_target_name upload_named_file upload_missing_remote_directory text_transfers_report_actual_destinations` 验证已有目录保留源文件名，`/test.img.gz` 直接使用指定名称，支持无扩展名和空格。检查仅创建一次，重名时默认拒绝，`-f` 使用实际回执。缺失目录 `/test.img.gz/` 或父目录时禁止写入。`cargo test --locked --offline -p cloud139 --test client_operations_test upload_reports_missing_remote_directory` 核对父目录错误、来源和 `is_not_found()`。 |
| 13.8 | `cargo test --locked --offline -p cloud139 --lib services::download::transfer::tests` 验证下载断流、错误响应、已有文件及进度重试。[download_dir_paging_test](../../../../packages/lib/src/tests/download_dir_paging_test.rs) 核对下载链接的业务错误和空 CDN 地址的回退。[文件流测试](../../../../packages/lib/tests/open_file_test.rs) 核对响应长度、区间、断流和签名地址脱敏。 `recursive_download_replaces_completed_file_and_stops_at_failure` 只在 mock 上运行 `download -r /`，检查默认 `./download`，首项替换、第二项失败保留原件、第三项不请求，退出 1。 |
| 13.9 | [personal_pc_test](../../../../packages/lib/src/tests/personal_pc_test.rs) 和 `cargo test --locked --offline -p cloud139 --lib client::api::upload::tests` 核对 PC 请求头、上传权益由远端判断。用 [sync_executor_test](../../../../packages/lib/tests/sync_executor_test.rs) 核对上传分片或完成请求失败时保留原同步目标。用 mock 覆盖大文件权益错误。 `commands_test` 的 `upload_uses_configured_part_size_and_short_tail` 通过临时 TOML 设置 `custom_upload_part_size=2`，核对 5 字节按 2、2、1 拆分，每片偏移、PUT 内容、确认字节和一次完成请求。`services::upload::transfer::tests` 补充第 101 片取地址、重试、创建不重放及完成响应丢失复核。丢失时仅用 `/file/get` 核对 ID、父目录、类型、大小及 SHA-256，复核失败保留原错误。完成回执的实际名称优先，普通上传缺名时按 ID 查询。 |
| 13.12 | 运行 `cargo test --locked --offline -p cloud139 --lib personal_pc_test` 和 `cargo test --locked --offline -p cloud139-cli --test commands_test upload_without_parts`。空文件创建请求须声明一个偏移量和长度均为 0 的分片。响应含有效新文件 ID 但无分片时，`rapidUpload=true`、`exist=true` 或文件为空均可成功，非空且无确认则返回 1。再运行 `cargo test --locked --offline -p cloud139 --test upload_stream_test empty_stream`，核对服务端返回上传地址时仅发送一次 `Content-Length: 0` 的空 PUT，再调用一次 `/file/complete`。 |
| 13.13 | `cargo test --locked --offline -p cloud139 --lib client::api::personal::transfer::tests` 使用虚拟时钟验证单个分片有进展时可超过 90 秒，最后一次请求体进展后停滞 90 秒则超时，并区分请求体未交完和等待响应。 |
| 13.14 | 目录测试的 `batch_copy_and_move_reuse_source_directory_pages` 对各 302 个源文件断言只有 8 次列表请求和一次批量写入。`recursive_upload_reuses_each_parents_listing_for_multiple_files` 对两个父目录的 242 个文件核对列表次数、上传请求和内容哈希。`recursive_upload_resolves_deep_destination_ancestors_once` 核对多层目标的 21 次列表请求，`recursive_upload_rejects_a_child_that_aliases_an_ancestor_of_the_target` 验证目录循环会阻止写入。`recursive_upload_checks_names_assigned_by_the_server` 核对已确认的新文件名参与后续冲突检查。`rename_reads_each_parent_page_once_and_checks_later_conflicts` 核对重命名复用列表且能发现后续页的同名目录。 |
| 13.15 | `log_file_test` 分别在 debug 和 release 下运行。核对仅 debug 默认写入 `./logs/`，默认路径不可用时命令仍能执行，显式文件和目录覆盖默认位置，已有目录和以 `/` 结尾的新目录每次生成独立的 `.log`。核对全局参数在子命令前后生效、日志路径冲突在请求前报错、同步 JSON 仍为单行、分页和 HTTP 429 的事件数匹配实际请求，以及签名下载链接未写入日志。`sync_retries_list_request_and_succeeds` 核对断连重试分别记录。 |

## 同步和清理

用 `presentation::output::sync::tests` 检查 48、72、74、80、120 列的预览框。确认长统计按整项换行，长路径和冲突原因放不下时去掉边框并保留全文。使用 `NO_EMOJI=1` 或 `NO_COLOR=1` 时仍保留边框。用 `sync_preview_displays_text_summary_in_both_modes_without_uploading` 检查管道输出和零上传请求。

用 `sync_scan_and_pagination_errors_have_distinct_exit_codes` 核对分页和同步参数错误为 2、`invalid_arguments`。同步源缺失为 1、`command_failed`，扫描超时为 1、`timeout`。这些错误的 NDJSON 只有开始和结束事件。另用 `sync_uploads_single_file_and_rejects_a_prune_of_the_entire_target` 和 `verified_sync_dry_run_has_no_content_reads_and_refuses_to_prune_an_empty_scope` 检查单文件 `--delete` 和排除后没有源文件的 `--verify --delete`，两者在扫描本地源后返回 2。

用 `conflicts_in_verify_preview_are_reported_without_execution_errors` 核对校验预览保留冲突记录且不输出执行错误。用 `sync_distinguishes_failed_and_partially_completed_transfers` 和 `verified_sync_counts_created_directories_alongside_conflicts` 核对全部失败和部分完成的汇总。执行部分失败时按 13.20 核对 NDJSON 仍有 `result`，随后 `command_finished.exit_code=1`。

用 `sync_identifies_missing_remote_directory_before_transfer` 核对普通上传、下载预览和校验同步的远程目录缺失提示、退出码 1 和零写请求。已有文件占用目录路径时仍提示路径不是目录。用 `sync_reports_missing_remote_directory_and_preserves_source` 核对规范化路径、原始错误和 `is_not_found()`。

| 用例 | 覆盖与定位 |
| --- | --- |
| 13.7 | `cargo test --locked --offline -p cloud139-cli --bin cloud139 sync_args_test` 核对并发、方向和 `--format json`。再跑 `storage_support_test` 中的 `invalid_command_arguments_are_rejected_before_token_refresh`，覆盖 `--verify` 方向、并发和非法排除规则。 `ndjson_sync_limits_active_transfers_to_jobs` 对两个新目标各下载 10 个文件，按事件统计同时活动的文件数，峰值分别为 2、8，核对全部文件内容。 |
| 13.10 | 目录测试的 `sync_upload_shares_name_preflight_and_checks_known_ids` 在同一父目录并发新增三个文件、替换一个文件。每页一项时扫描和名称预检各两页，确认文件用 7 次 `/file/get` 和 2 次 `/file/batchGet`。覆盖批量乱序、详情延迟可见、ID 错配、改名无法确认时保留备份。目录测试的 `verified_sync` 用例覆盖 302 个未变化文件在执行阶段零列表请求、缺哈希时按 ID 读取一次、拒绝哈希与文件名不符的内容寻址对象、同大小修复、空源清理拒绝、发布前校验、清理前复核保留/删除对象及远端竞态。`pc_sync`、`ordinary_sync` 用例覆盖保留旧内容备份与祖先、只回收实际生成格式（前缀 + 24 位字母数字）的中断上传临时副本并保留同前缀目录与非匹配名字、`sync -r --replace-directories` 仅允许替换完整纳入扫描的同名目录（未授权时即使开启 `--delete` 仍报冲突并保留目录）、按扫描 ID 清理和先子后父。 |
| 13.11 | 用 `sync_executor_test` 核对下载复用扫描 ID、保护计划后新增或编辑的同名文件、目标变化或源文件消失时取消清理，以及创建目录遇到同名文件时保留文件并继续其他操作。目录测试的 `sync_json` 用例核对计划和实际变更、部分失败跳过清理，以及发布成功但备份回收失败时仍报告已发布文件。`sync_retry_test` 核对暂时性列表错误可以恢复、响应 JSON 结构错误时不重试。 `sync_download_observes_mtime_tolerance_and_restores_timestamp` 核对同大小下载时间差 2 秒跳过、3 秒下载并恢复云端时间。`sync_preview_reports_conflict_and_delete_protects_excluded_descendants` 核对冲突时预览返回 0、执行返回 1，均报告冲突且不清理。移除冲突后只清理未排除项。 |

## 终端进度

**13.23** 运行 `cargo test --locked --offline -p cloud139-cli --bin cloud139 presentation::` 验证 28 至 80 列下上传、下载的剩余时间靠右对齐、未知总量、等待确认、重试重置与完成统计。终端呈现另做人工核对，使用临时个人云配置指向回环 mock，提供足够慢的成功分片 PUT 和一次失败响应。

- 让 stderr 连接终端，以默认文本格式分别运行单文件及目录的上传、下载和有实际传输的 `sync`。检查“☁️ ↑ 上传到云端”和“💻 ↓ 下载到本地”、字节、速率、剩余时间及批量计数。改变速率和已传输量时，“剩余 x 秒”的“秒”字应与上一行的百分号对齐。延迟上传响应时右侧显示“等待确认”，不再显示倒计时。成功或失败后清除临时框，成功摘要在 stdout，失败明细在 stderr。
- 用含多个小文件和子目录的夹具，通过伪终端捕获 stderr。让第一个文件持续超过一次刷新，延迟创建子目录 1 秒，再连续秒传多个文件。固定 80 列、关闭调试且没有警告时，文件间保持进度框，建目录期间显示累计完成数，不出现“等待确认”。分别让最后一个文件成功和失败，检查四行进度框只在最终结果或错误前清除一次。
- 在 24 列终端检查单行传输仍有 ☁️ 或 💻，宽度不足时先省略图标再裁剪文字。分别设置 `NO_COLOR=1` 和 `NO_EMOJI=1`，检查颜色和图标独立关闭，方向文字仍保留。检查 48、80、120 列的列表边框与完整路径，提前关闭管道应无 panic。
- 用新目标重做并重定向 stderr，再分别用 `--format json`、`--format ndjson` 运行。确认没有终端进度条控制序列，结构化 stdout 按 13.19、13.20 解析。无交互终端或未观察到刷新时，注明未验证。

### 终端原生进度

使用 13.23 的回环 mock 和独立配置，在测试子进程中清除 `TMUX`、`STY`，设置 `TERM=xterm-ghostty`、`TERM_PROGRAM=ghostty`，用伪终端捕获 stderr。慢请求延迟至少 300 毫秒，短命令用单测覆盖。分开检查 stderr、stdout 和日志文件，只有 stderr 可含 `OSC 9;4`。

| 场景 | 预期 |
| --- | --- |
| 登录、`ls`、`quota`、`search`、`mkdir`、`cp`、`mv`、`rename`、`rm`、同步预览和校验同步 | 等待时发状态 3，成功后发 0。容量占比不作为命令进度。涉及固定地址的请求使用本地替代端点 |
| 上传、下载和普通同步 | 已知非零总量时发状态 1，百分比与进度框一致，目录按整批计算。未知或零总量显示忙碌。最后一次上报为未满 100 的百分比时，成功补齐 100 再发 0。只上报过忙碌时直接发 0 |
| 失败和中断 | 模拟服务端拒绝后发 2 再发 0。忙碌期间向测试进程发送 SIGINT，退出码为 130，最后一条状态为 0 |
| 短命令、旧版 iTerm2、tmux、未知终端、重定向 stderr、JSON、NDJSON | 不发送任何原生进度序列。用单测验证相同状态在 10 秒后重发 |

## Rust SDK 专项

下列测试位于 [packages/lib/tests](../../../../packages/lib/tests)。用工作区全量测试，或按表中目标运行 `cargo test --locked --offline -p cloud139 --test <目标>`。单独报告 SDK 和 CLI 的验证结果。

| 用例 | 目标与断言 |
| --- | --- |
| 13.23a | `config_test` 核对同一存储的过期快照、跨路径写回和并发新建均返回 `Changed`，已有配置保持不变。 |
| 13.24 | `list_thumbnails_test` 的 `directory_order_is_sent_on_every_cursor_page` 核对普通列表与每个游标页的名称和修改时间升降序一致，普通列表返回整数总数，`next_page_with_info` 返回路径和后续页标记，默认按修改时间降序。同一测试集还核对缩略图规格及签名地址脱敏、惰性分页和结束条件、`metadata` 与结构化业务错误。用 `entry_ref_test` 核对文件和目录的 `Entry.id`、根目录标识 `/`、列表缺少有效 ID 或类型时报错，以及 `PersonalDrive::resolve_id` 复用已有 ID 时零请求。删除和取直链的 `EntryRef::validate_non_root` 预检应在本地拒绝根路径别名、根 ID 和无效 ID。 |
| 13.24a | `entry_ref_test` 用 `&Entry` 或 `EntryRef::Id` 调用 `list`、`open_file_with_options`、`download_url` 和单文件下载。单文件读取直接使用 ID，带路径的目录引用核实身份并保留子项路径，按非根 ID 普通列目录时 `path` 为 `None`。每次取直链只请求一次 `getDownloadUrl`，不打开签名地址。按 ID 下载拒绝不安全的文件名。 |
| 13.24b | `entry_ref_test` 核对 `locate_entry` 每层一次 `/file/get` 且不列目录，仅传 ID 时按需补全路径，同层多个 ID 使用 `/file/batchGet`，乱序响应按 ID 对齐，公共祖先只查询一次。逐项失败、缺项或重复时禁止提交写操作。读操作复用命中条目、循环返回反查超限、递归列表和下载保留空目录、删除确认路径和递归保护、改名提交时 `RenameResult.changed` 为 true、同名不变时为 false，核对 `entry` 的实际名称、路径和 ID、`cp` 混合路径与 `Located` 引用批量复制、`mv` 拒绝移动到自身子目录、`cp` 拒绝对反查后被同名替换的条目提交操作。`search_test` 对路径、纯 ID 和 `Located` 三种搜索范围都拒绝越界结果。 |
| 13.24c | `file_version_test` 校验 `FileVersionCache` 在同长度改写、替换文件并还原修改时间后返回最新摘要。上传可显式用 `with_version_cache` 复用版本，覆盖时仍须完整校验。 |
| 13.25 | `open_file_test` 核对完整读取、字节区间、响应范围和长度、异常断流。 `upload_stream_test` 核对声明长度与 SHA-256、顺序分片、秒传不消费输入、错误请求不外发。`ConflictPolicy` 默认拒绝同名，`AllowFileConflict` 仅允许文件与文件同名，遇到同名目录时不提交创建请求。 |
| 13.26 | `async_api_test` 编译检查异步接口的 Send 约束，测试共享类型及零超时拒绝。 `connection_reuse_test` 核对复用连接。 `client_progress_test` 核对上传、下载、同步进度与失败回调，检查 `upload` 和 `download` 返回实际云端和本地路径。 `predicted_destination_never_appends_a_second_file_name` 核对最终文件路径已被目录占用时拒绝写入、不再追加名称。`client_operations_test` 核对个人云操作和本地路径前置检查，验证 `mkdir_all` 只在新建目标时返回 true，`upload::UploadOptions` 默认使用 `UploadConflict::Reject`。`file_version_test` 核对单文件条件替换、拒绝不完整摘要、目录误用和过期版本，并保留更改后的文件。用目录测试的 `ordinary_multipart_upload_preserves_server_selected_name_and_never_trashes` 核对 `upload_with_options` 返回云端分配的实际名称，同名文件允许提交时仍不回收旧文件。`batch_poll_is_read_only_and_returns_results_by_source` 核对普通和受管客户端轮询同一任务都按源标识返回成功、失败和未知，不提交写入、不发出写入事件。用 `client_operations_test` 中的 `sync_preview` 和 `reserved_sync_names` 用例核对预览不传输、不写入、不触发操作回调，确认后复用原扫描结果。检查计划文件数、总字节数及校验与跳过的区别。存在冲突时，逐项预览、摘要和报告都不计入已取消的清理操作。 |

阶段 13 可以单独运行。缺少断言时记为待补用例，已有源码行为说明也不能作为测试已通过的证据。

## 终端交互

使用[交互模式回归](interactive.md)中的 `offline-tui` 专用构建和回环模拟服务执行 A01–A15。执行前确认状态目录、配置和日志均属于本轮夹具。

递归列表通过 `/file/search` 的递归游标按父 ID 分组，拒绝缺失父目录、目录循环、重复标识和同级重名，保留空目录。普通列表使用 `/file/search` 并关闭递归，校验总数与分页一致。覆盖短页拼接、首屏不预取、缺失总数报错。按需游标保持 `/file/list`。

## 本地故障恢复

每次变更配置格式、任务库或 CLI 初始化顺序时，按[独立启动约束](../../../../docs/specs/clean.md)运行上方 clean 用例。仅在隔离夹具内确认删除，严禁对真实用户目录运行清理。clean 不初始化文件日志，无需检查请求日志文件。

- `clean_test` 禁用可用的 Tokio 工作线程，传入损坏的配置、无效日志路径和管道确认文本。检查退出码 2、未生成日志、原文件未变及帮助信息。
- `paths::clean` 核对失效发现记录、服务锁、链接和确认前目标变化。
- `CLEAN.recovery` 默认仅勾选运行数据，确认页回车返回。清理后两份配置原样保留，未发请求。`CLEAN.select` 验证默认不勾选配置、取消无写入及多选确认。未勾选时显示「请选择要清理的内容」，隐藏已选数量和预计释放空间。`CLEAN.narrow` 检查窄屏逐项询问，末次确认默认取消。
- `CLEAN.busy` 验证服务占用保护、停止后清理旧版库及再次启动。`CLEAN.partial` 在确认时变更配置，核对逐项失败及原授权失效。`CLEAN.empty` 确认空环境不创建目录或日志。
