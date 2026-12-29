# 路径与分页

## 路径分页与故障

| 用例 | 覆盖与定位 |
| --- | --- |
| 13.1 | [directory_operations_test](../../../../../packages/cli/tests/directory_operations_test.rs) 的 `root_mutations_are_rejected_for_personal_storage_without_network` 检查路径根别名；`server_root_id_alias_is_rejected_before_delete_or_rename` 检查服务端根 ID 与实际变更请求。[api_path_paging_test](../../../../../packages/lib/src/tests/api_path_paging_test.rs) 核对库内路径查找拒绝根 ID 子项。 |
| 13.2 | `listing_validates_pagination_and_export_errors` 核对普通 `ls -p 0`、`ls -s 0` 返回 2，诊断与搜索一致且不带路径，续期和远程请求均为零，越过末页保留总数，递归忽略分页参数，导出父目录缺失时报错。`recursive_listing_limits_directory_depth` 和 `recursive_listing_limits_total_entries` 核对深度 256、总条目 100,000 时成功，分别增加 1 后返回 1 且无部分 JSON。`request_logs.test.mjs` 用虚构分页验证根目录查重和清理确认，同时核对回收结果归档、请求预算和峰值。`fixture_tool.test.mjs` 核对夹具内容、空目录、同长度文件的哈希差异和符号链接拒绝。 |
| 13.3 | [pagination_cursor_guard_test](../../../../../packages/lib/src/tests/pagination_cursor_guard_test.rs) 与目录用例中的 `recursive_listing_collects_all_pages_empty_dirs_and_detects_cycles`、`ordinary_ls_rejects_cursor_cycles` 覆盖分页游标和目录循环。`failed_or_missing_listing_data_is_never_treated_as_empty` 核对失败或缺数据的列表。[列表请求测试](../../../../../packages/lib/tests/list_thumbnails_test.rs) 的 `recursive_and_default_lists_skip_thumbnails_including_lookup` 核对默认列表、递归列表和路径查找均不请求缩略图。 |
| 13.4 | [remote_path_test](../../../../../packages/lib/src/tests/remote_path_test.rs) 的 `normalizes_root_aliases_and_checks_names`，以及目录用例的 `malicious_names_and_local_kind_conflicts_fail_before_writes`、`symlinks_in_upload_and_download_are_rejected` 及大小写、Unicode 冲突用例。检查绝对路径、穿越、Windows 设备名、链接和类型冲突。记录平台条件，核对临时根外及受保护文件未被覆盖。 |

递归列表通过 `/file/search` 的递归游标按父 ID 分组，拒绝缺失父目录、目录循环、重复标识和同级重名，保留空目录。普通列表使用 `/file/search` 并关闭递归，校验总数与分页一致。覆盖短页拼接、首屏不预取。用 `inconsistent_total_restarts_both_listings_without_mixing_pages` 和 `counted_listing_rejects_missing_or_inconsistent_totals` 核对普通及递归查询遇到总数矛盾时从第一页重读，依次等待 300、800、2000 毫秒，最多重试三次，不混用旧页。缺失总数和游标循环直接报错。按需游标保持 `/file/list`。
