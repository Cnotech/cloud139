# 阶段 3 · 单文件目标路径、上传目录、空目录和重名

令 `UP="$CLOUD/s03"`。每条独立用例使用未占用的目标。失败前后对比清单。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 3.1 | `c139 upload "$FIX/tree" "$UP/keep"` | 0。结果在 `keep/tree`，与 `tree` 完整清单一致。 |
| 3.2 | `c139 upload "$FIX/tree/" "$UP/contents"` | 0。内容直接放在 `contents`，保留两个空目录。 |
| 3.3 | 分别上传 `"$FIX/empty"` 到 `"$UP/empty-container"`，`"$FIX/empty/"` 到 `"$UP/empty-contents"`。 | 0。结果分别是空的 `empty-container/empty` 和 `empty-contents`。 |
| 3.4 | `c139 upload "$FIX/tree" "$UP/missing/parents/dest"` | 0。创建缺失的目录，`dest/tree` 与夹具清单一致。 |
| 3.5 | 建好 `"$UP/same"` 后上传 `"$FIX/same-v1/same.bin"`。 | 0。下载内容为 AAAA，记录 SHA-256。 |
| 3.6 | 向同一目标上传 `"$FIX/same-v2/same.bin"`。 | 1。报告冲突的远程目标文件并提示 `--force` 会由云端分配名称。原名仍为 AAAA，清单不变。 |
| 3.7 | 重做 3.6，增加 `--force`。 | 0。原名为 AAAA，新名称为 BBBB。下载分别核对 SHA-256，登记新名称。 |
| 3.8 | 建好 `"$UP/file-conflict"`，将 `"$FIX/tree-as-file/tree"` 上传到其中。再上传 `"$FIX/tree"` 到同一目录，各试一次默认和 `--force`。 | 首次 0，两个目录上传均为 1。指出远程冲突路径及已有文件，建议改名或更换上传目标目录，不提示使用 `--force`。普通文件 `tree` 及目录清单不变。 |
| 3.9 | `c139 mkdir -p "$UP/dir-conflict/same.bin"` 后用 `--force` 上传 `"$FIX/same-v2/same.bin"` 到 `"$UP/dir-conflict"`。 | 1。目标的同名目录与清单不变。 |
| 3.10 | 尝试上传不存在的本地文件。再分别将 `"$FIX/files/a.txt"` 上传到 `"$UP/absent/"` 和 `"$UP/absent/b.txt"`。 | 均为 1。前者标出本地路径，后两次标出缺失的云端目录并提示 `cloud139 mkdir -p`。不创建云端条目。 |
| 3.10a | 先执行 `c139 mkdir -p "$UP/named"`，再执行 `c139 upload "$FIX/same-v1/same.bin" "$UP/named/test.img.gz"`。 | 0。直接创建 `named/test.img.gz`，未改名或回收，下载内容为 AAAA。 |
| 3.10b | 向 3.10a 的同一路径上传 `"$FIX/same-v2/same.bin"`，再加 `-f` 重做。 | 默认返回 1，未写入。加 `-f` 返回 0，原文件保留，新文件名与成功回执一致，下载内容为 BBBB。 |
| 3.11 | 先上传 `"$FIX/same-v1/"` 到 `"$UP/same-directory"`，再上传 `"$FIX/same-v2/"` 到同一处。 | 首次 0，第二次 1。第二次 stdout 为空，stderr 先汇总“目录上传未完成，失败 1 个”，再列“上传 same.bin 失败”和冲突路径，只提示一次 `--force`。目录内仍只有 AAAA。 |
| 3.12 | 用 `--force` 重做 3.11 的第二次上传。 | 0。按 3.7 核对两个名称和 SHA-256。 |
| 3.13 | 将本轮生成的同一个非空文件依次上传到两个已建好的独立空目录。 | 两次均返回 0。分别下载文件，SHA-256 均与本地原件一致。用日志确认第二次是否发出 `cdn_upload_part` 请求。服务端仍要求上传分片时，记录结果，秒传行为由离线用例 13.12、13.19 验证。 |
| 3.14 | 在新目标用 `--format ndjson` 上传本轮独有的非空文件，再以该格式下载。每次分别保存 stdout 和 stderr。 | 均为 0。核对逐文件开始、结束及 `result.status=completed`。有分片请求时，上传成功快照的已确认字节等于文件大小。下载后核对 SHA-256。刷新节奏和超时见离线用例 13.21、13.22。 |
| 3.15 | `c139 upload "$FIX/zero" "$UP/zero-test"`，再递归下载 `"$UP/zero-test/zero"` 到新路径。 | 均为 0。清单与 `zero.json` 一致，包含大小为 0 的 `empty.bin`，核对空文件 SHA-256。 |
| 3.16 | 预建空目录 `"$UP/zero-single"`，执行 `c139 upload "$FIX/zero/empty.bin" "$UP/zero-single"`，再单独下载该文件到新路径。 | 均为 0。确认下载文件存在、大小为 0，SHA-256 与本地原件一致。服务端直接创建空文件时无需分片上传请求。 |

分片大小、末片内容、秒传确认字段、目录创建失败与逐文件失败由离线用例 13.5、13.9、13.12 确定性验证。交互终端检查见[离线用例 13.23](../offline/progress.md#终端进度)。

## 阶段 4 · 上传结果的内容基线

| 用例 | 操作与预期 |
| --- | --- |
| 4.1 | `c139 ls -R "$CLOUD/s03" -o "$LOCAL/logs/upload-baseline.json"`。确认目标层级、类型、空目录和新名称。 |
| 4.2 | 把 3.1、3.2、3.4 的结果分别下载到新路径。逐一与 `tree` 的本地清单比较。 |
| 4.3 | 比对所有冲突用例的前后清单，确认失败后原内容保留，强制上传后能找到新内容。新对象都记入台账。 |
