# 日志约定

命令选项、输出字段和日志文件位置见[日志与输出](../logging.md)。

业务代码统一通过所在包的宏记录日志。CLI 日志器渲染终端输出并协调 `MultiProgress` 重绘，库日志通过 `log` 交给宿主。实现见 [CLI 日志器](../../packages/cli/src/logger/mod.rs)和[库日志器](../../packages/lib/src/utils/logger.rs)。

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
- 库通过 [`TransferProgress`](../../packages/lib/src/progress.rs)报告传输进度。进度按字节更新，重试从头开始时重置，传输结束时收尾。CLI 的进度条实现见 [`presentation/progress/display.rs`](../../packages/cli/src/presentation/progress/display.rs)。

扫码登录的二维码和提示只显示在终端的标准错误中，不写入日志文件。登录和传输共用临时状态的绘制与清除机制。二维码包含临时会话信息，请勿分享终端截图。取公钥与扫码轮询按各自的固定端点计数。排版见[登录输出规范](cli-output.md#登录)。

## 分享脱敏

分享 ID 可用于构造访问地址。客户端与服务端均不得记录分享 ID、链接、提取码、分享文案、会话票据、访问响应或剪贴板内容。排查时使用固定端点名、操作类别、计数、耗时及安全错误码。参数解析失败也不回显原始命令。创建和详情的主动输出不写入日志。

使用[分享终端用例](../../.agents/skills/cloud139-e2e-test/references/share.md)比对客户端与服务日志。两个客户端连接同一服务时，只允许发起端显示详情。

## 启动版本

普通子命令记录 `event=command_start command=ls version=v6.0.0`，交互进程记录 `event=interactive_start role=client pid=123 version=v6.0.0`（示例，服务端为 `role=server`）。`clean` 只初始化终端调试级别，不打开日志文件。

交互客户端每次收到连接事件时按设置页相同的语义版本优先级比较双方版本。版本相同时沿用启动记录，版本不一致时补记 `event=version_mismatch client_version=v6.0.0 server_version=v5.9.0`。重绘不重复记录。

## 交互服务启动

客户端自动创建服务进程后记录 `event=server_start child_pid=… outcome=spawned`。用 `child_pid` 查找同一时段 `role=server` 的启动记录。等待结果带 `elapsed_ms`，从开始创建进程算起。

| `outcome` | 含义 |
| --- | --- |
| `ready`、`rediscovered` | 已就绪，或未收到就绪消息但复查发现了可用实例 |
| `exit`、`signal`、`unknown` | 就绪前退出，分别记录退出码 `exit_code`、Unix 终止信号 `signal` 或未知退出状态 |
| `timeout`、`eof`、`read_error` | 等待超过 10 秒、管道已关闭但尚未取得退出状态，或读取失败 |
| `replaced` | 就绪消息与发现记录对应的进程不同 |

`event=server_start_failed` 中的 `pid` 是记录错误的进程。客户端的 `stage` 区分创建进程、读取就绪消息、查询退出状态、发现实例和只读复查任务库。服务端的 `stage` 区分脱离终端、准备目录、获取实例锁和清理旧记录、保护路径、打开任务库、监听、读取地址及发布记录。系统和 SQLite 错误按可用信息附加 `io_kind`、`os_code` 或 `sqlite_code`，不复制子进程输出、连接令牌或错误原文。

## 扫码登录事件

排查扫码延迟可用 `cloud139 --log-file ./logs/ login qrcode`，每次自动新建文件。也可用 `cloud139 -v debug login qrcode` 在终端查看。对照下列事件的时间戳区分网络等待、提示切换和凭据校验。

| 调试事件 | 含义 |
| --- | --- |
| `qr_poll` | `state=waiting` 等待扫码，`scanned` 等待手机确认，`confirmed` 收到确认，`failed` 查询失败，`expired` 本地等待到期。确认时 `scan_observed=false` 表示轮询跳过了中间状态 |
| `qr_retry` | `retry` 和 `limit` 为本轮重试序号和上限，`timeout` 标记是否超时。具体耗时见此前 `/user/thirdlogin` 的 `http_request_end` |
| `qr_prompt` | `state=shown` 显示二维码，`scanned` 替换为手机确认提示，`confirmed` 切换到验证提示，`cleared` 清除临时内容 |
| `qr_verify_start`、`qr_verify_end` | 确认后开始和结束凭据校验，`ok` 标记校验结果 |

## Windows 文件拖入

排查 Windows 文件拖入时查看客户端日志。`event=windows_drop` 记录输入状态、触发事件、已缓存的字节数和距上次输入的毫秒数。焦点变化和鼠标移动不会中断路径收集，也不会重置计时。`state=candidate trigger=timeout` 表示已等待输入结束，接下来查看 `event=drop_paths` 的解析结果。日志不记录按键内容和路径原文。

## 请求计数

交互服务启用文件日志后，每次云端目录读取失败都会记录 `event=directory_read_failed`。`view=mkdir` 表示新建目录前查重，数字 `view` 表示浏览视图。`page` 表示页码，`by_id` 表示是否按目录 ID 读取，`phase=resolve|list` 区分定位目录和读取页面。`kind`、`status`、`code` 分别为错误类别、HTTP 错误状态和八位数字业务码，缺失的状态或业务码显示为 `-`。`retries` 为已经重试的次数，`retry` 表示是否继续自动重试。云端路径核实失败记录 `event=metadata_read_failed`，沿用上述错误类别、状态、业务码和重试字段。正常查无目标不记为故障。事件不包含路径、对象 ID 或服务端响应原文。客户端与服务分别记录日志，排查云端请求时查看服务端日志。

每次调用请求封装时记录 `event=http_request_start`，重试也单独记录。按 `endpoint` 统计开始事件即可得到尝试次数。用 `request_id` 配对 `event=http_request_end` 查看 `status`、`elapsed_ms` 和 `outcome`。未获得响应时 `status=-`。请求尚未返回就停止等待时，记录一次 `status=- outcome=dropped` 并刷新日志。这只说明本地等待结束，云端写入结果仍需核实。进程被强制终止或日志写入失败时仍可能缺少结束事件。

交互客户端打开任务详情，或任务完成后原地更新详情时，在调试日志中写入 `event=task_detail`。用 `task_id`、`job_id` 关联任务和批次，`attempt` 表示尝试次数，`receipts` 表示当前尝试中已有回执的步骤数。事件还包含状态、提交时间、来源修改时间、大小和可用的来源及原目标 SHA-256。缺失值用 `-` 表示，不记录文件名、路径或服务端返回的说明。

交互同步的 `/file/list` 开始事件带有 `operation=sync`、`direction=upload|download` 和 `phase=scan|execute|confirm`，分别表示生成计划、执行和确认基线。按每条开始事件分组，可区分并发浏览、同步方向及阶段。同方向的多条规则合并统计。

签名 POST 的耗时包括 HTTP 响应和 JSON 解码，`outcome=ok` 表示这两步成功。续期请求记录读取响应文本的耗时。CDN 下载以收到响应头为止，分片上传记录到收到响应。端点来自协议常量或固定标签，请求头、请求体及带签名的地址均不进入请求日志。

上传分片的请求体全部交给 HTTP 客户端时，调试日志记录 `event=upload_part_body_ready`。连续 90 秒无新请求体字节或分片响应时，超时错误和调试事件 `event=upload_part_idle_timeout` 会记录分片编号、`phase=sending_body`（请求体未全部交付）或 `phase=awaiting_response`（请求体已交付但未收到响应），以及 `idle_seconds`、`body_bytes` 和 `part_bytes`。这只反映本地请求体进度，不能确认数据何时到达服务端。

`sync` 的 `event=sync_phase_start` 和 `event=sync_phase_end` 分别标记 `phase=scan` 与 `phase=execute`。检查执行阶段有多少次 `/file/list` 时，只统计该区间的开始事件。
