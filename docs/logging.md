# 日志与输出

业务代码统一通过所在包的宏记录日志。CLI 日志器渲染终端输出并协调 `MultiProgress` 重绘，库日志通过 `log` 交给宿主。实现见 [CLI 日志器](../packages/cli/src/logger/mod.rs)和[库日志器](../packages/lib/src/utils/logger.rs)。

| 宏 | 用途 |
| --- | --- |
| `step!` | 操作阶段 |
| `info!` | 普通提示 |
| `success!` | 操作成功 |
| `warn!` | 值得关注的情况 |
| `error!` | 执行失败 |
| `debug!` | 排查细节，CLI 使用 `-v debug` 输出到终端，使用 `--log-file` 写入文件 |

- 自有消息用简体中文说明动作或结果。调试字段用稳定的英文 `key=value`，例如 `status=403`。日志宏自带级别前缀。
- 各级日志都应排除凭据和带签名的 URL。记录请求或响应时按需提取安全字段，例如 HTTP 方法和状态码。
- CLI 的 stdout 只承载结果和预览。警告、错误、修复提示和调试信息统一写入 stderr。终端错误行与提示行分别以 `❌ 错误` 和 `💡 提示` 开头，排版与降级规则见[错误和提示](cli-output.md#错误和提示)。正常运行时隐藏一般过程日志，`-v debug` 在子命令前开启详细日志。JSON 和 NDJSON 关闭终端进度条。
- 终端布局和配色遵循[控制台输出规范](cli-output.md)。非空的 `NO_COLOR` 关闭颜色，非空的 `NO_EMOJI` 关闭装饰性图标。
- 库通过 [`TransferProgress`](../packages/lib/src/progress.rs)报告传输进度。进度按字节更新，重试从头开始时重置，传输结束时收尾。CLI 的进度条实现见 [`presentation/progress/display.rs`](../packages/cli/src/presentation/progress/display.rs)。

扫码登录的二维码和提示只显示在终端的标准错误中，不写入日志文件。登录和传输共用临时状态的绘制与清除机制。二维码包含临时会话信息，请勿分享终端截图。取公钥与扫码轮询按各自的固定端点计数。排版见[登录输出规范](cli-output.md#登录)。

排查扫码延迟可用 `cloud139 --log-file ./logs/ login qrcode`，每次自动新建文件。也可用 `cloud139 -v debug login qrcode` 在终端查看。对照下列事件的时间戳区分网络等待、提示切换和凭据校验。

| 调试事件 | 含义 |
| --- | --- |
| `qr_poll` | `state=waiting` 等待扫码，`scanned` 等待手机确认，`confirmed` 收到确认，`failed` 查询失败，`expired` 本地等待到期。确认时 `scan_observed=false` 表示轮询跳过了中间状态 |
| `qr_retry` | `retry` 和 `limit` 为本轮重试序号和上限，`timeout` 标记是否超时。具体耗时见此前 `/user/thirdlogin` 的 `http_request_end` |
| `qr_prompt` | `state=shown` 显示二维码，`scanned` 替换为手机确认提示，`confirmed` 切换到验证提示，`cleared` 清除临时内容 |
| `qr_verify_start`、`qr_verify_end` | 确认后开始和结束凭据校验，`ok` 标记校验结果 |

## 标准输出格式

文件和目录的修改时间在文本中默认显示为北京时间（UTC+8），包括管道和重定向。JSON、NDJSON 和 `-o` 导出的 `modified` 保留 UTC。格式和示例见[修改时间规范](cli-output.md#修改时间规范)。

- `text` 为默认值，提供终端文本和自动刷新的传输进度。`ls` 与 `search` 重定向时只输出制表符分隔的大小、修改时间和完整路径。
- `json` 在命令执行结束时输出一行 JSON 结果。`sync` 使用同步报告，`ls` 和 `search` 分别使用自己的列表导出结构。`quota` 返回以字节为单位的 `totalBytes`、`usedBytes`、`freeBytes`，其他业务命令提供操作状态。
- `ndjson` 每行输出一个 UTF-8 JSON 事件。公共字段为 `schema_version`（当前为 `1`）、`command` 和 `event`。事件写出时立即刷新 stdout。解析参数、帮助和版本提示由 CLI 参数解析器输出。

| 事件 | 内容 |
| --- | --- |
| `command_started`、`command_finished` | 命令开始与结束，结束时包括 `exit_code`，失败时额外提供 `error_code` |
| `result` | `result` 字段中的业务结果。复制或移动全部完成后返回 `status: completed` 和目标目录 `target` |
| `list_directory`、`list_entry` | 目录元数据和目录中的条目，`entry.path` 为条目的完整云端路径 |
| `search_page`、`search_entry` | 搜索起点、页码、每页数量、匹配总数，以及每项的 `entry` 对象（含完整云端路径）。空页只发页信息和命令生命周期事件 |
| `sync_plan` | 预览中的文件和目录变更，包括路径和操作 |
| `transfer_started`、`transfer_restarted`、`transfer_progress`、`transfer_finished` | 每个文件的传输进度与结束状态 |

`download --get-url` 的文本结果只包含一行直链。JSON 结果和 NDJSON 的 `result` 对象均包含 `status`（`url_resolved`）和 `url`。不产生传输事件。直链可能包含临时签名，收集日志时请排除该命令的 stdout。

`mkdir` 的结果包含 `path` 和 `status`。新建目录和使用 `-p` 保留已有目录时，状态均为 `directory_ready`。

`rename` 的结果包含 `name` 和 `status`。改名成功为 `renamed`，源存在且名称未变为 `unchanged`。

`rm` 的确认提示写入 stderr。JSON 结果和 NDJSON 的 `result` 对象均包含 `path` 和 `status`。移入回收站时 `status` 为 `trashed`，取消时为 `cancelled`。两者退出码均为 0。

传输事件使用 `transfer_id` 区分文件，使用从 `1` 开始的 `attempt` 区分重试。 校验同步跳过哈希相同的文件时，只计入同步结果的 `skipped`。数据变化时，每秒输出一次快照。开始、重试和结束事件即时写出，重试和结束前会先写出尚未输出的进度。调用方遇到外部终止时可保留最后一个完整事件。

`bytes_processed` 是本次尝试交给上传 HTTP 请求体或已写入本地临时下载文件的字节数。`bytes_confirmed` 统计云端已确认的上传分片字节数。上传成功事件还要求云端完成文件提交。秒传的处理字节数为零。`total_bytes` 未知时为 `null`。`elapsed_ms` 从本次尝试的数据传输阶段开始计时（上传哈希在此前计算），`average_bytes_per_sec` 为已处理字节数除以这段时间，数据传输阶段开始前为 `null`。

`ls` 和 `search` 的分页参数错误以及 `sync` 参数错误在 NDJSON 结束事件中使用 `invalid_arguments` 和退出码 2。同步扫描失败使用退出码 1，超时为 `timeout`，其他扫描失败为 `command_failed`。

## 日志文件

调试构建（默认的 `cargo run`）在启动命令的工作目录下自动创建 `logs/`，每次运行使用新文件。默认目录不可写或与命令输入输出冲突时跳过自动记录，命令照常执行。发布构建（`cargo run --release`）默认不写日志文件。帮助、版本和交互入口预检失败时不创建日志。

全局参数 `--log-file <PATH>` 优先于默认设置，放在子命令前后均可。

| 示例 | 写入位置 |
| --- | --- |
| `cloud139 --log-file trace.log ls /` | 新建指定文件，已有文件不会被覆盖 |
| `cloud139 ls / --log-file ./logs` | 若 `./logs` 已是目录，在其中新建一个 `.log` 文件。路径不存在时按文件名处理 |
| `cloud139 interactive --log-file ./debug/session/` | 末尾的 `/` 明确指定目录，缺少的各级目录会自动创建 |

自动命名包含 UTC 时间、命令名或进程角色、进程号，例如 `cloud139-20261225T090100.123Z-server-12345.log`。交互客户端与它新启动的服务在同一目录分别写入 `client` 和 `server` 日志。指定文件名时该名称用于客户端。复用已有服务或使用 `--connect` 时，服务端沿用启动时的日志设置。排查目录加载失败时查看服务端日志里的 `event=directory_read_failed`。

排查 Windows 文件拖入时查看客户端日志。`event=windows_drop` 记录输入状态、触发事件、已缓存的字节数和距上次输入的毫秒数。焦点变化和鼠标移动不会中断路径收集，也不会重置计时。`state=candidate trigger=timeout` 表示已等待输入结束，接下来查看 `event=drop_paths` 的解析结果。日志不记录按键内容和路径原文。

显式指定的文件已存在、无法创建或与命令输入输出冲突时，CLI 在远端调用前以退出码 1 结束。文件按行写入 CLI 和库的纯文本日志，使用毫秒时间戳 `ts_ms`。终端仍按原规则输出。服务端错误详情通过终端查看，文件保留错误级别、请求状态和命令退出码。运行中写入日志失败会提示一次，命令继续执行。

## 请求计数

交互服务启用文件日志后，每次云端目录读取失败都会记录 `event=directory_read_failed`。`view=mkdir` 表示新建目录前查重，数字 `view` 表示浏览视图。`page` 表示页码，`by_id` 表示是否按目录 ID 读取，`phase=resolve|list` 区分定位目录和读取页面。`kind`、`status`、`code` 分别为错误类别、HTTP 错误状态和八位数字业务码，缺失的状态或业务码显示为 `-`。`retries` 为已经重试的次数，`retry` 表示是否继续自动重试。云端路径核实失败记录 `event=metadata_read_failed`，沿用上述错误类别、状态、业务码和重试字段。正常查无目标不记为故障。事件不包含路径、对象 ID 或服务端响应原文。客户端与服务分别记录日志，排查云端请求时查看服务端日志。

每次调用请求封装时记录 `event=http_request_start`，重试也单独记录。按 `endpoint` 统计开始事件即可得到尝试次数。用 `request_id` 配对 `event=http_request_end` 查看 `status`、`elapsed_ms` 和 `outcome`。未获得响应时 `status=-`。请求尚未返回就停止等待时，记录一次 `status=- outcome=dropped` 并刷新日志。这只说明本地等待结束，云端写入结果仍需核实。进程被强制终止或日志写入失败时仍可能缺少结束事件。

交互客户端打开任务详情，或任务完成后原地更新详情时，在调试日志中写入 `event=task_detail`。用 `task_id`、`job_id` 关联任务和批次，`attempt` 表示尝试次数，`receipts` 表示当前尝试中已有回执的步骤数。事件还包含状态、提交时间、来源修改时间、大小和可用的来源及原目标 SHA-256。缺失值用 `-` 表示，不记录文件名、路径或服务端返回的说明。

交互同步的 `/file/list` 开始事件带有 `operation=sync`、`direction=upload|download` 和 `phase=scan|execute|confirm`，分别表示生成计划、执行和确认基线。按每条开始事件分组，可区分并发浏览、同步方向及阶段。同方向的多条规则合并统计。

签名 POST 的耗时包括 HTTP 响应和 JSON 解码，`outcome=ok` 表示这两步成功。续期请求记录读取响应文本的耗时。CDN 下载以收到响应头为止，分片上传记录到收到响应。端点来自协议常量或固定标签，请求头、请求体及带签名的地址均不进入请求日志。

上传分片的请求体全部交给 HTTP 客户端时，调试日志记录 `event=upload_part_body_ready`。连续 90 秒无新请求体字节或分片响应时，超时错误和调试事件 `event=upload_part_idle_timeout` 会记录分片编号、`phase=sending_body`（请求体未全部交付）或 `phase=awaiting_response`（请求体已交付但未收到响应），以及 `idle_seconds`、`body_bytes` 和 `part_bytes`。这只反映本地请求体进度，不能确认数据何时到达服务端。

`sync` 的 `event=sync_phase_start` 和 `event=sync_phase_end` 分别标记 `phase=scan` 与 `phase=execute`。检查执行阶段有多少次 `/file/list` 时，只统计该区间的开始事件。
