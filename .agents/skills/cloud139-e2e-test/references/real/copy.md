# 阶段 6 · 复制

令 `CP="$CLOUD/s06"`。上传 `tree` 到 `$CP/source`，将 `files/` 和 `duplicates/` 分别上传到 `$CP/files`、`$CP/dup`。目录源为 `"$CP/source/tree"`。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 6.1 | 创建空目标 `"$CP/dest-single"`。 | 0，轮询确认。 |
| 6.2 | 将目录源复制到 `dest-single`。 | 0，源仍在，目标 `dest-single/tree` 的清单一致。 |
| 6.3 | 单独创建空目标 `"$CP/dest-multi"`。 | 0，目标为空。 |
| 6.4 | 以 `REQUEST_LIMITS='/file/batchCopy=1'` 在一次命令中复制 `files/a.txt` 和 `files/b.txt` 到 `dest-multi`。 | 0，源与目标均有对应文件，哈希一致。日志中批量复制请求最多 1 次。 |
| 6.5 | 复制目录到自身，再加 `--force` 复制到其 `nested`。 | 均为 1，源不变。 |
| 6.6 | 用 `files/blocker.bin` 和另一个缺失路径分别作目标。 | 均为 1，源与目标状态不变。 |
| 6.7 | 在独立目标放同名非空 `tree`，再用 `--force` 复制目录源过去。 | 1，两个目录清单不变。 |
| 6.8 | 在另一目标放普通文件 `tree`，再用 `--force` 复制目录源过去。 | 1，目录和同名文件均不变。 |
| 6.9 | 先用 `c139 mkdir "$CP/file-repeat"` 建好并确认空目标，再执行两次 `c139 cp "$CP/files/a.txt" "$CP/file-repeat"`，两次之间确认首次复制已完成。 | 首次 0，第二次 1，重复前后的快照一致。 |
| 6.10 | 在 6.9 的目标加 `--force` 重试同名文件。 | 云端确认全部成功后核对原目标、新副本名称与哈希、源文件。 |
| 6.11 | 用 `--force` 将 `dup/left/shared.txt`、`dup/right/shared.txt` 一起复制到 `dest-multi`。 | 1，两个同名源与目标清单不变。 |
| 6.12 | 先建空目标 `dest-preflight`，混合提交一个有效源和一个缺失源。 | 1，有效源也未复制，目标仍为空。 |
