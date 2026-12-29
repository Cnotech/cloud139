# 结构化输出与搜索

## 结构化输出

`--format` 是全局参数，默认 `text`。命令执行时，`json` 将最终结果写为一行，`ndjson` 将事件逐行写入 stdout，两种格式的日志均走 stderr。参数解析、帮助和版本输出由 CLI 参数解析器处理。事件字段见[标准输出格式](../../../../../docs/logging.md#标准输出格式)。

```bash
cargo test --locked --offline -p cloud139-cli --test commands_test
cargo test --locked --offline -p cloud139-cli --test directory_operations_test ndjson_
cargo test --locked --offline -p cloud139-cli --test directory_operations_test structured_formats
cargo test --locked --offline -p cloud139-cli --test directory_operations_test json_transfer_commands
cargo test --locked --offline -p cloud139-cli --test log_file_test
cargo test --locked --offline -p cloud139 --test client_progress_test
```

命令输出和传输事件的断言见 [commands_test](../../../../../packages/cli/tests/commands_test.rs) 和 [structured_output](../../../../../packages/cli/tests/directory_operations/structured_output.rs)。

| 用例 | 命令和断言 |
| --- | --- |
| 13.16 | `commands_test` 核对全局 `--format` 放在子命令前后。帮助和版本保持文本，非法格式和缺参返回 2，诊断走 stderr。用 `sync_scan_and_pagination_errors_have_distinct_exit_codes` 核对分页和同步参数错误返回 2、`invalid_arguments`。用 `rejected_root_paths_keep_the_command_error_and_skip_confirmation` 核对 `rm` 与 `download --get-url` 拒绝根路径别名时返回 1、`command_failed`，stderr 指明路径且不询问。以上 NDJSON 都只含开始和结束事件。 |
| 13.17 | `ls` 核对默认输出与显式 `text` 一致。分页 JSON 为单行对象，递归 JSON 为单行数组，NDJSON 分别为目录、条目和命令生命周期事件。JSON 与 `-o` 核对 `items[].path`，NDJSON 核对 `entry.path`，覆盖根目录下的文件和目录及子目录下带空格的 UTF-8 文件名。另核对分页字段、空目录、修改时间、缺失字段和签名地址。 |
| 13.18 | `cp`、`mv`、`mkdir`、`rename`、`rm` 核对 JSON 和 NDJSON 的业务状态与关键字段。`mkdir` 成功时无论是否新建都返回 `directory_ready` 和 `path`。`rm` 的提示只在 stderr，取消和成功回收分别返回 `cancelled`、`trashed` 和目标路径，退出码均为 0。失败的 `login` 核对退出码、配置原字节和 stdout、stderr 无虚构 Token。用 `rename_unchanged_checks_source_and_never_submits_an_update` 核对同名重命名仍检查源存在，结果为 `unchanged` 且没有更新请求。成功的 `login` 见[离线用例 1.7](authentication.md#配置和认证)。 |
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

用 [cli-output.test.mjs](../../scripts/tui/cli-output.test.mjs) 的前三组真实子进程断言核对 13.28 及 output.export 的搜索部分（文本、JSON、NDJSON 分别验证成功导出与写入失败），复用 O00 记录。离线构建要求配置地址与回环模拟服务一致，路由、搜索、容量和续期均使用夹具。禁止对真实配置运行。ls 导出及下列库、参数断言仍要分别命中。

- `cargo test --locked --offline --workspace search` 核对库的搜索路由和顶层响应、无范围字段的全盘查询、按目录 ID 搜索、分页闭区间、同名结果、UTC 时间及越界路径拒绝。全盘搜索只查一次路由和一次 `/SearchFile`，不列目录。缺少路由或目标不是目录时不搜索。
- `storage_support_test` 核对非个人云、纯空白关键词、非法路径、页码、每页上限和分页溢出，非法参数退出 2 且不触发续期。用 `commands_test` 的 `search_preflight_keeps_credentials_and_output_untouched` 核对无效页码的 NDJSON 结束事件，以及 `-o` 与 `--log-file` 冲突时退出 1，文件不创建。
- 用 `empty_search_distinguishes_out_of_range_page` 区分零命中和越过末页。总数大于零时显示“第 N 页为空，共 M 项”，管道仍无数据行。NDJSON 空页在生命周期事件之间只发 `search_page`，保留页码和总数。用 `search_reports_only_the_remote_directory` 核对缺失的远程搜索目录，诊断不回显关键词。
- 文本终端分别以 48、80、120 列检查边框、图标、完整路径及时间列收缩。时间表头为 `修改时间 (UTC+8)`，终端和管道均将 UTC 的 `2026-11-17 16:19:40` 显示为 `2026-11-18 00:19:40`，JSON 保留 UTC。零命中时终端显示“🔎 未找到匹配项”，设置 `NO_EMOJI=1` 后只显示“未找到匹配项”。管道不含表头、ANSI 或图标，零命中无数据行。JSON 和 NDJSON 的命令级成功输出见 2.11–2.13。
