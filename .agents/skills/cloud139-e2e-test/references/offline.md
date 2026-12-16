# 离线回归和故障用例

使用虚构凭据、临时配置和只监听回环地址的 mock。运行前审查所选测试的请求目标。需要网络获取依赖时单独处理，缓存就绪后给 Cargo 加 `--locked --offline`。此选项只控制 Cargo 下载，测试的网络访问需另行隔离。若使用代理限制外连，在测试进程中将 HTTP、HTTPS 和 ALL_PROXY 指向不可用的回环端口，只让 localhost、127.0.0.1、::1 直连。

缓存就绪后，用 `cargo test --workspace --locked --offline` 跑全量离线回归，包含等待真实 90 秒空闲超时的本地 mock 用例。定向回归可把用例表中的测试名作为 Cargo 过滤条件。仅报告实际运行并命中相关断言的用例。

手动执行离线 CLI 用例时，也通过[统一日志运行器](real-run.md#日志收集与分析)采集日志。Cargo 测试中的 CLI 子进程由各测试夹具管理。

```bash
cargo test --locked --offline -p cloud139-cli --test commands_test
cargo test --locked --offline -p cloud139-cli --test directory_operations_test
cargo test --locked --offline -p cloud139-cli --test storage_support_test
cargo test --locked --offline -p cloud139-cli --test sync_retry_test
cargo test --locked --offline -p cloud139-cli --test log_file_test
cargo test --locked --offline -p cloud139 --lib api_path_paging_test
cargo test --locked --offline -p cloud139 --lib pagination_cursor_guard_test
cargo test --locked --offline -p cloud139 --lib download_dir_paging_test
cargo test --locked --offline -p cloud139 --lib personal_pc_test
```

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
| 13.16 | `commands_test` 核对全局 `--format` 放在子命令前后。帮助和版本保持文本，非法格式和缺参返回 2，诊断走 stderr。进入 `sync` 前置检查后的参数错误用 NDJSON 返回两个生命周期事件和 `invalid_arguments`。 |
| 13.17 | `ls` 核对默认输出与显式 `text` 一致。分页 JSON 为单行对象，递归 JSON 为单行数组，NDJSON 分别为目录、条目和命令生命周期事件。覆盖 UTF-8 名称、分页字段、空目录及 `-o` 文件导出。核对修改时间、缺失字段和签名地址的处理，见下方断言。 |
| 13.18 | `cp`、`mv`、`mkdir`、`rename`、`rm` 核对 JSON 和 NDJSON 的业务状态与关键字段。失败的 `login` 核对退出码、配置原字节和 stdout、stderr 无虚构 Token。成功的 `login` 见[真实用例 1.7](real-run.md)。 |
| 13.19 | `upload`、`download` 核对单文件 JSON 结果、落盘内容和目录 NDJSON 逐文件事件。不同文件使用不同 `transfer_id`，同一文件的事件使用相同 ID。核对服务器确认字节、秒传计数为零、未知下载大小为 `null`。 |
| 13.20 | `sync` 核对预览有计划且无传输和写请求，执行有传输和实际变更，校验跳过的文件没有传输事件。下载收到半包后重试保留 `transfer_id`、递增 `attempt` 并重置计数和计时。另一文件业务失败时保留已成功的变更和待清理文件，最终退出 1。 |
| 13.21 | `ndjson_flushes_upload_progress_before_caller_timeout` 让 mock 收完分片但暂缓响应，从尚在运行的子进程读取完整事件。核对一秒刷新、无变化时无重复快照、已处理与已确认字节、平均速度。模拟调用方终止并核对 stdout 中最后一个完整事件。 |
| 13.22 | `ndjson_reports_upload_idle_timeout_with_last_progress` 等待 CLI 自身的 90 秒分片空闲超时。核对失败的传输快照、`command_finished.error_code=timeout`、stderr 的 `phase=awaiting_response` 与字节字段，以及文件日志的请求体交付和超时事件。单独运行约需 90 秒。 |

用 `ls_renders_entries_and_writes_json_for_both_listing_modes` 核对 13.17 的导出结果。普通和递归列表均应将 `2026-01-10T11:00:00+08:00` 转为 UTC 的 `2026-01-10 03:00:00`。普通列表还要核对缺失的 `modified` 和 `size` 分别输出空字符串和 `0`，服务端返回的缩略图签名地址不出现在导出文件中。

通用 NDJSON 断言核对每行完整 JSON、换行终止、协议版本、命令名、生命周期事件唯一且顺序正确，以及事件退出码与进程一致。请求日志和 SDK 进度回调另有测试，见 13.15 及 `client_progress_test`。

## 命令参数和存储类型

| 用例 | 覆盖与定位 |
| --- | --- |
| 非个人云（1.3） | [storage_support_test](../../../../packages/cli/tests/storage_support_test.rs) 验证 CLI 和库操作拒绝非 `personal_new`，在续期、传输和进度初始化之前失败。 |
| 13.6 | [storage_support_test](../../../../packages/cli/tests/storage_support_test.rs) 核对配置错误和续期前校验。CLI 缺少必需参数为 2。配置隔离、失败登录和并发写回见下节。 |

## 配置和认证

用 `config_errors_never_print_toml_or_credentials` 验证损坏的配置仅输出定位信息和通用说明，标准输出和错误输出均不含原始凭据。库的 `parse_errors_omit_credentials_from_every_cause` 还会逐层检查错误链。

用 `cargo test --locked --offline -p cloud139-cli --bin cloud139 config` 跑配置相关测试。现有 [config_startup_test](../../../../packages/cli/src/tests/config_startup_test.rs) 验证独立配置路径、续期写回原路径、超时和并发续期。[config_atomic_test](../../../../packages/cli/src/tests/config_atomic_test.rs) 验证并发保存和写入失败后的文件完整性。

- **1.4 路径选择**：显式 `--config` 只使用指定路径；缺失或无效时应报错。省略时先用工作目录，缺失才查临时 HOME 的 `.config/cloud139/cloud139rc.toml`。需要核对整套顺序时，在能隔离默认配置目录的平台放置可区分的虚构配置，用本地 mock 验证。若已有测试只覆盖部分分支，据实记录。
- **1.4 失败登录**：用临时用户目录，执行 `login --token '!invalid!'`。分别指定不存在的配置、已存在的虚构配置，退出码均为 1，前者仍不存在，后者字节不变。Token 解析失败的落盘行为用 CLI 子进程核对。有效格式 Token 被服务端拒绝时，由库的 `login_rejects_failed_root_listing` 和 CLI 的 `rejected_login_does_not_create_or_overwrite_config` 分别验证认证错误和持久化边界。完整登录链路见[真实用例](real-run.md)。
- **1.4 登录凭据格式**：`auth_test` 核对纯 Base64 和带 `Basic ` 前缀的输入生成相同配置，配置中的 `authorization` 为纯 Base64。`login_returns_resolved_config_after_root_listing` 用本地 mock 核对带前缀的输入在请求中只出现一个 `Basic ` 前缀。
- **1.4 续期响应**：成功响应需提供 `token` 和 `expiretime`。库的 `auth_refresh_test` 核对有效期来自响应，拒绝失败 HTTP 状态、非正或溢出的有效期。CLI 的 `startup_refresh_failures_keep_config_and_release_lock` 核对缺少所需字段时配置原字节不变，且释放配置锁。
- CLI 子进程使用独立 HOME、XDG_CONFIG_HOME 和 USERPROFILE。显式指定配置的用例沿用临时路径。平台目录无法可靠隔离时，可在库或配置层注入候选路径验证。

## 路径分页与故障

| 用例 | 覆盖与定位 |
| --- | --- |
| 13.1 | [directory_operations_test](../../../../packages/cli/tests/directory_operations_test.rs) 的 `root_mutations_are_rejected_for_personal_storage_without_network` 检查路径根别名；`server_root_id_alias_is_rejected_before_delete_or_rename` 检查服务端根 ID 与实际变更请求。[api_path_paging_test](../../../../packages/lib/src/tests/api_path_paging_test.rs) 核对库内路径查找拒绝根 ID 子项。 |
| 13.3 | [pagination_cursor_guard_test](../../../../packages/lib/src/tests/pagination_cursor_guard_test.rs) 与目录用例中的 `recursive_listing_collects_all_pages_empty_dirs_and_detects_cycles`、`ordinary_ls_rejects_cursor_cycles` 覆盖分页游标和目录循环。`failed_or_missing_listing_data_is_never_treated_as_empty` 核对失败或缺数据的列表。[列表请求测试](../../../../packages/lib/tests/list_thumbnails_test.rs) 的 `recursive_and_default_lists_skip_thumbnails_including_lookup` 核对默认列表、递归列表和路径查找均不请求缩略图。 |
| 13.4 | [remote_path_test](../../../../packages/lib/src/tests/remote_path_test.rs) 的 `normalizes_root_aliases_and_checks_names`，以及目录用例的 `malicious_names_and_local_kind_conflicts_fail_before_writes`、`symlinks_in_upload_and_download_are_rejected` 及大小写、Unicode 冲突用例。检查绝对路径、穿越、Windows 设备名、链接和类型冲突。记录平台条件，核对临时根外及受保护文件未被覆盖。 |
| 13.5 | 目录用例覆盖上传部分失败、批量条目失败、分页重试与断连、下载大小不符、失败列表和上传回执缺失。看 `upload_and_batch_errors_propagate_partial_failure`、`recursive_upload_retries_the_failed_page_without_replaying_writes` 和 `recursive_download_validates_listed_size_without_content_length`。确认已完成部分、重试范围和错误结果。 |
| 13.8 | `cargo test --locked --offline -p cloud139 --lib services::download::tests` 验证下载断流、错误响应、已有文件及进度重试。[download_dir_paging_test](../../../../packages/lib/src/tests/download_dir_paging_test.rs) 核对下载链接的业务错误和空 CDN 地址的回退。[文件流测试](../../../../packages/lib/tests/open_file_test.rs) 核对响应长度、区间、断流和签名地址脱敏。 |
| 13.9 | [personal_pc_test](../../../../packages/lib/src/tests/personal_pc_test.rs) 和 `cargo test --locked --offline -p cloud139 --lib client::api::upload::tests` 核对 PC 请求头、上传权益由远端判断、分片和完成失败时保留原同步目标。用 mock 覆盖大文件权益错误。 |
| 13.12 | `cargo test --locked --offline -p cloud139 --lib personal_pc_test::rapid_upload_` 核对 `rapidUpload: true` 且无分片时返回成功，未确认秒传且无分片时返回失败。 |
| 13.13 | `cargo test --locked --offline -p cloud139 --lib client::api::personal::transfer::tests` 使用虚拟时钟验证单个分片有进展时可超过 90 秒，最后一次请求体进展后停滞 90 秒则超时，并区分请求体未交完和等待响应。 |
| 13.14 | 目录测试的 `batch_copy_and_move_reuse_source_directory_pages` 对各 302 个源文件断言只有 8 次列表请求和一次批量写入。`recursive_upload_reuses_each_parents_listing_for_multiple_files` 对两个父目录的 242 个文件核对列表次数、上传请求和内容哈希。`recursive_upload_resolves_deep_destination_ancestors_once` 核对多层目标的 21 次列表请求，`recursive_upload_rejects_a_child_that_aliases_an_ancestor_of_the_target` 验证目录循环会阻止写入。`recursive_upload_checks_names_assigned_by_the_server` 核对已确认的新文件名参与后续冲突检查。`rename_reads_each_parent_page_once_and_checks_later_conflicts` 核对重命名复用列表且能发现后续页的同名目录。 |
| 13.15 | `log_file_test` 核对全局参数在子命令前后生效、日志路径冲突在请求前报错、同步 JSON 仍为单行、分页和 HTTP 429 的事件数匹配实际请求，以及签名下载链接未写入日志。`sync_retries_list_request_and_succeeds` 核对断连重试分别记录。 |

## 同步和清理

| 用例 | 覆盖与定位 |
| --- | --- |
| 13.7 | `cargo test --locked --offline -p cloud139-cli --bin cloud139 sync_args_test` 核对并发、方向和 `--format json`。再跑 `storage_support_test` 中的 `invalid_command_arguments_are_rejected_before_token_refresh`，覆盖 `--verify` 方向、并发和非法排除规则。 |
| 13.10 | 目录测试的 `verified_sync` 用例覆盖 302 个未变化文件在执行阶段零列表请求、缺哈希时按 ID 读取一次、拒绝哈希与文件名不符的内容寻址对象、同大小修复、空源清理拒绝、发布前校验、清理前复核保留/删除对象及远端竞态。`pc_sync`、`ordinary_sync` 用例覆盖保留旧内容备份与祖先、只回收实际生成格式（前缀 + 24 位字母数字）的中断上传临时副本并保留同前缀目录与非匹配名字、目录替换范围、按扫描 ID 清理和先子后父。 |
| 13.11 | 目录测试的 `sync_json` 用例核对计划和实际变更、部分失败跳过清理，以及发布成功但备份回收失败时仍报告已发布文件。`sync_retry_test` 核对暂时性列表错误可以恢复、响应 JSON 结构错误时不重试。 |

阶段 13 可以单独运行。缺少断言时记为待补用例，已有源码行为说明也不能作为测试已通过的证据。
