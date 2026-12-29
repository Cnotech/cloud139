# SDK 专项

## Rust SDK 专项

下列测试位于 [packages/lib/tests](../../../../../packages/lib/tests)。用工作区全量测试，或按表中目标运行 `cargo test --locked --offline -p cloud139 --test <目标>`。单独报告 SDK 和 CLI 的验证结果。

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
