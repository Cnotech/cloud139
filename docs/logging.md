# 日志与输出

默认情况下，命令把结果和预览写到标准输出（stdout），把进度、确认提示、警告和错误写到标准错误（stderr）。用管道处理结果时，可以单独保存诊断信息。

```sh
# 将根目录列表保存为 JSON，诊断信息单独写入文件
cloud139 --format json ls / > files.json 2> diagnostics.log

# 在终端查看详细日志
cloud139 -v debug ls /
```

## 标准输出格式

用 `--format` 选择输出格式。设置 `NO_COLOR=1` 可关闭颜色，设置 `NO_EMOJI=1` 可关闭装饰性图标。选择 `json` 或 `ndjson` 时不显示终端进度条。

文件和目录的修改时间在文本中默认显示为北京时间（UTC+8），包括管道和重定向。JSON、NDJSON 和 `-o` 导出的 `modified` 保留 UTC。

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

传输事件使用 `transfer_id` 区分文件，使用从 `1` 开始的 `attempt` 区分重试。校验同步跳过哈希相同的文件时，只计入同步结果的 `skipped`。数据变化时，每秒输出一次快照。开始、重试和结束事件即时写出，重试和结束前会先写出尚未输出的进度。调用方遇到外部终止时可保留最后一个完整事件。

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

显式指定的文件已存在、无法创建或与命令输入输出冲突时，CLI 在远端调用前以退出码 1 结束。文件按行写入 CLI 和库的纯文本日志，使用毫秒时间戳 `ts_ms`。终端仍按原规则输出。服务端错误详情通过终端查看，文件保留错误级别、请求状态和命令退出码。运行中写入日志失败会提示一次，命令继续执行。

## 排查扫码延迟

```sh
# 每次登录在 logs 目录中新建日志文件
cloud139 --log-file ./logs/ login qrcode

# 直接在终端查看扫码过程
cloud139 -v debug login qrcode
```

二维码只显示在终端的标准错误中，不写入日志文件。二维码含有临时会话信息，请勿分享终端截图。

查看 `qr_poll` 事件的 `state` 字段。`waiting` 表示等待扫码，`scanned` 表示等待手机确认，`confirmed` 表示已收到确认。若已确认但还未登录，可对照 `qr_verify_start` 和 `qr_verify_end` 的时间戳查看凭据校验耗时。

## 排查 Windows 文件拖入

在客户端日志里查找 `event=windows_drop`。看到 `state=candidate trigger=timeout` 时，客户端已等待输入结束，接下来查看 `event=drop_paths` 的路径解析结果。日志不记录按键内容和路径原文。
