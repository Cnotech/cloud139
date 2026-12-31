# 日志与输出

命令结果和预览写入标准输出（stdout），进度、确认提示、警告和错误写入标准错误（stderr）。

```sh
# 分别保存命令结果和诊断信息
cloud139 --format json ls / > files.json 2> diagnostics.log

# 在终端查看详细日志，-v 放在子命令前
cloud139 -v debug ls /
```

各子命令启动时会记录一条 debug 日志，包含当前程序版本，例如 `version=v6.0.0`。交互客户端握手发现版本不一致时，另记一条 `event=version_mismatch`，标明客户端和服务端版本。交互界面运行期间，请用 `--log-file` 或将 `-v debug` 的 stderr 重定向到文件查看详细日志。`clean` 只支持在 stderr 查看启动日志。

## 标准输出格式

| `--format` | 输出内容 |
| --- | --- |
| `text`（默认） | 终端文本，传输时显示进度条。`NO_COLOR=1` 关闭颜色，`NO_EMOJI=1` 关闭装饰图标 |
| `json` | 命令结束时输出一行 JSON 结果 |
| `ndjson` | 每行一个 UTF-8 JSON 事件，写出后立即刷新 |

两种 JSON 格式都不显示终端进度条。各命令的结果字段见[命令参考](cli.md)。

分享命令的 `result` 含 `action`。列表省略链接和提取码，创建与详情输出需要保密。`share open` 缺码时结构化模式不交互，`command_finished.error_code` 提供分享错误分类。见[分享命令](cli.md#share)。

### NDJSON 事件

每个事件包含 `schema_version`（当前为 `1`）、`command` 和 `event`。脚本可按 `event` 区分以下内容。

| 事件 | 内容 |
| --- | --- |
| `command_started`、`command_finished` | 命令开始和结束。结束时含 `exit_code`，失败时另有 `error_code` |
| `result` | `result` 字段中的命令结果 |
| `list_directory`、`list_entry`、`search_page`、`search_entry` | [目录、搜索页和条目](cli.md#列表与搜索结果) |
| `sync_plan` | [同步预览](cli.md#json-同步报告)中的单项操作 |
| `transfer_started`、`transfer_restarted`、`transfer_progress`、`transfer_finished` | 文件传输开始、重试、进度和结束 |

用 `transfer_id` 区分文件，`attempt` 从 1 开始标记每次尝试。进度有变化时每秒输出一次，开始、重试和结束事件即时输出。

| 传输字段 | 含义 |
| --- | --- |
| `bytes_processed` | 本次已交给上传请求或写入下载临时文件的字节数。秒传为 0 |
| `bytes_confirmed` | 云端已确认的上传分片字节数。上传成功还需要云端完成文件提交 |
| `total_bytes` | 文件总字节数，未知时为 `null` |
| `elapsed_ms`、`average_bytes_per_sec` | 本次传输的耗时和平均速度，不计上传前的哈希计算时间。传输前速度为 `null` |

## 日志文件

发布构建默认不写日志文件。调试构建默认在当前目录的 `logs/` 下每次新建一个文件。目录不可写或与命令输入输出冲突时，跳过自动记录。

`--log-file` 可放在子命令前后，优先于默认设置。`clean` 不写文件日志。

| 示例 | 写入位置 |
| --- | --- |
| `cloud139 --log-file trace.log ls /` | 新建指定文件，不覆盖已有文件 |
| `cloud139 ls / --log-file ./logs` | 已有目录内自动新建 `.log` 文件。路径不存在时按文件名处理 |
| `cloud139 interactive --log-file ./debug/session/` | 末尾 `/` 表示目录，自动创建缺失的各级目录 |

自动文件名包含 UTC 时间、命令名或进程角色和进程号。交互客户端与它启动的服务分别记录 `client` 和 `server` 日志。指定文件名时该名称用于客户端，已有服务沿用启动时的日志设置。

交互模式启动失败时，查看客户端日志中的 `event=server_start`，按 `child_pid` 对照服务端日志的 `event=server_start_failed`。进程在日志初始化前退出时可能只有客户端日志。可以在相同工作目录下运行 `cloud139 interactive --server` 查看服务端错误，原命令指定了 `--config` 时需使用相同参数。详见[交互服务启动日志](development/logging.md#交互服务启动)。

显式指定的文件无法创建或与输入输出冲突时，命令在访问云端前返回 1。运行中写入失败只提示一次，命令继续执行。日志按行记录纯文本，`ts_ms` 为毫秒时间戳。

分享诊断信息前，请移除凭据、二维码、连接令牌和带签名的下载链接。
