# 阶段 7 · 重命名

名称取 `/file/update` 返回的实际名称。自动分配新名称时文本、JSON 和 NDJSON 均应反映该名称，交互队列使用回执的实际路径。回执缺失、身份不符或名称不合法时不得报告请求名为成功落点。

令 `REN="$CLOUD/s07"`。上传 `tree` 到 `$REN/source`，将 `files/` 上传到 `$REN/files`。冲突夹具放在 `$REN/conflict`，其中有非空目录 `tree`、`taken` 和普通文件 `blocker.bin`。用目录上传创建这些父目录，再放单文件。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 7.1 | `c139 rename "$REN/files/a.txt" renamed-a.txt` | 0，显示“重命名完成”，旧名消失，新文件哈希一致。 |
| 7.2 | `c139 rename "$REN/source/tree" renamed-tree` | 0，旧路径消失，非空目录及其空子目录完整。 |
| 7.3 | 将 7.2 的结果再重命名为 `renamed-tree`。 | 0，显示“名称相同，无需重命名”，清单不变，不发起 `/file/update`。 |
| 7.4 | 重命名缺失的源为 `new-name`。 | 1，源与目标均未创建。 |
| 7.5 | 用 `--force` 将 `conflict/tree` 改为 `taken`。 | 1，两个目录不变。 |
| 7.6 | 用 `--force` 将 `conflict/tree` 改为 `blocker.bin`。 | 1，目录与文件不变。 |
| 7.7 | 创建 `files/taken-dir`，再用 `--force` 将 `files/b.txt` 改为该目录名。 | 1，文件与目录不变。 |
| 7.8 | 将 `files/renamed-a.txt` 改为现名，分别用 JSON 和 NDJSON。 | 0，结果状态为 `unchanged`，`name` 为现名。文件哈希和清单不变。 |
| 7.9 | 执行 `c139 upload "$FIX/files/" "$REN/repeat"`。把 `repeat/a.txt` 改为 `b.txt`，分别试默认和 `--force`。 | 默认返回 1，清单不变。`--force` 允许提交。服务端接受后确认源路径消失，按实际名称定位源内容并登记原目标的结果。 |
