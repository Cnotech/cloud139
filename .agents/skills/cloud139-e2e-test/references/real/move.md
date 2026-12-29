# 阶段 8 · 移动

令 `MV="$CLOUD/s08"`。上传 `tree` 到 `$MV/source`，将 `files/` 上传到 `$MV/files`，建好独立空目标 `dest-dir`、`dest-multi`。另准备 `conflict-source/tree`、`conflict-dir/tree` 两个非空目录，在 `conflict-file` 中放普通文件 `tree`。将 `files/` 与 `other-files/` 分别上传到 `same-source` 和 `same-name`，得到同名但内容不同的 `a.txt`。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 8.1 | `c139 mv "$MV/source/tree" "$MV/dest-dir"` | 0，旧路径消失，目标 `dest-dir/tree` 出现。 |
| 8.2 | 列出并下载 8.1 的目标。 | 哈希、多层目录和空目录与夹具一致。 |
| 8.3 | 以 `REQUEST_LIMITS='/file/batchMove=1'` 同时将 `files/a.txt`、`files/b.txt` 移到 `dest-multi`。 | 0，两个源消失，目标哈希一致。日志中批量移动请求最多 1 次。 |
| 8.4 | 将 `conflict-source/tree` 移到自身及其 `nested`，再检查 `--force` 变体。 | 均为 1，目录清单不变。 |
| 8.5 | 用 `files/blocker.bin` 和缺失路径分别作目标。 | 均为 1，源与目标状态不变。 |
| 8.6 | 将 `same-source/a.txt` 移到 `same-name`。 | 1，源和目标哈希不变。 |
| 8.7 | 在 8.6 加 `--force`。 | 云端确认全部成功后检查源消失，核对目标的名称和对应哈希。 |
| 8.8 | 用 `--force` 将 `conflict-source/tree` 分别移到 `conflict-dir` 和 `conflict-file`。 | 均为 1，源与目标不变。 |
| 8.9 | 把 `duplicates/` 上传到 `dup`，建独立空目标。混合提交两个不同目录下的 `shared.txt`，再试有效源加缺失源。 | 均为 1。`--force` 下两个同名源也被拒绝。有效源未移动，目标仍为空。 |
| 8.10 | 把现有文件移到它自己的父目录。 | 1，文件不变。 |
