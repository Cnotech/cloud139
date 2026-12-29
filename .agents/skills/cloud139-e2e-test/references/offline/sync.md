# 同步与清理

## 同步和清理

用 `presentation::output::sync::tests` 检查 48、72、74、80、120 列的预览框。确认长统计按整项换行，长路径和冲突原因放不下时去掉边框并保留全文。使用 `NO_EMOJI=1` 或 `NO_COLOR=1` 时仍保留边框。用 `sync_preview_displays_text_summary_in_both_modes_without_uploading` 检查管道输出和零上传请求。

用 `sync_scan_and_pagination_errors_have_distinct_exit_codes` 核对分页和同步参数错误为 2、`invalid_arguments`。同步源缺失为 1、`command_failed`，扫描超时为 1、`timeout`。这些错误的 NDJSON 只有开始和结束事件。另用 `sync_uploads_single_file_and_rejects_a_prune_of_the_entire_target` 和 `verified_sync_dry_run_has_no_content_reads_and_refuses_to_prune_an_empty_scope` 检查单文件 `--delete` 和排除后没有源文件的 `--verify --delete`，两者在扫描本地源后返回 2。

用 `conflicts_in_verify_preview_are_reported_without_execution_errors` 核对校验预览保留冲突记录且不输出执行错误。用 `sync_distinguishes_failed_and_partially_completed_transfers` 和 `verified_sync_counts_created_directories_alongside_conflicts` 核对全部失败和部分完成的汇总。执行部分失败时按 13.20 核对 NDJSON 仍有 `result`，随后 `command_finished.exit_code=1`。

用 `sync_identifies_missing_remote_directory_before_transfer` 核对普通上传、下载预览和校验同步的远程目录缺失提示、退出码 1 和零写请求。已有文件占用目录路径时仍提示路径不是目录。用 `sync_reports_missing_remote_directory_and_preserves_source` 核对规范化路径、原始错误和 `is_not_found()`。

| 用例 | 覆盖与定位 |
| --- | --- |
| 13.7 | `cargo test --locked --offline -p cloud139-cli --bin cloud139 sync_args_test` 核对并发、方向和 `--format json`。再跑 `storage_support_test` 中的 `invalid_command_arguments_are_rejected_before_token_refresh`，覆盖 `--verify` 方向、并发和非法排除规则。 `ndjson_sync_limits_active_transfers_to_jobs` 对两个新目标各下载 10 个文件，按事件统计同时活动的文件数，峰值分别为 2、8，核对全部文件内容。 |
| 13.10 | 目录测试的 `sync_upload_shares_name_preflight_and_checks_known_ids` 在同一父目录并发新增三个文件、替换一个文件。每页一项时扫描和名称预检各两页，确认文件用 7 次 `/file/get` 和 2 次 `/file/batchGet`。覆盖批量乱序、详情延迟可见和 ID 错配。用 `sync_diagnoses_unapplied_rename_without_replaying_writes_or_pruning` 核对 10 个文件中 1 个改名未生效时，退出 1、成功 9 个、失败项为 `outcome_unknown`，记录临时名和回执匹配情况。创建和改名各 10 次，详情 25 次，额外核对一次父目录，禁止回收。用库的 `services::sync::confirmation` 和 `services::sync::publish` 覆盖详情迟到、回执身份错配、备份未确认和保护备份。目录测试的 `verified_sync` 用例覆盖 302 个未变化文件在执行阶段零列表请求、缺哈希时按 ID 读取一次、拒绝哈希与文件名不符的内容寻址对象、同大小修复、空源清理拒绝、发布前校验、清理前复核保留/删除对象及远端竞态。`pc_sync`、`ordinary_sync` 用例覆盖保留旧内容备份与祖先、只回收实际生成格式（前缀 + 24 位字母数字）的中断上传临时副本并保留同前缀目录与非匹配名字、`sync -r --replace-directories` 仅允许替换完整纳入扫描的同名目录（未授权时即使开启 `--delete` 仍报冲突并保留目录）、按扫描 ID 清理和先子后父。 |
| 13.11 | 用 `sync_executor_test` 核对下载复用扫描 ID、保护计划后新增或编辑的同名文件、目标变化或源文件消失时取消清理，以及创建目录遇到同名文件时保留文件并继续其他操作。目录测试的 `sync_json` 用例核对计划和实际变更、部分失败跳过清理，以及发布成功但备份回收失败时仍报告已发布文件。`sync_retry_test` 核对暂时性列表错误可以恢复、响应 JSON 结构错误时不重试。 `sync_download_observes_mtime_tolerance_and_restores_timestamp` 核对同大小下载时间差 2 秒跳过、3 秒下载并恢复云端时间。`sync_preview_reports_conflict_and_delete_protects_excluded_descendants` 核对冲突时预览返回 0、执行返回 1，均报告冲突且不清理。移除冲突后只清理未排除项。 |

**13.stability** 用目录测试的 `sync_stability` 核对 `--stable-for`、`--wait` 默认值、零等待、共享等待预算、暂缓和预览。以 CLI 实际输出、退出码、已发生的读写和未稳定文件原状态核验。
