# 列表、搜索、上传和下载

使用[真实测试环境](real-run.md)。云端路径均在 `$CLOUD` 内。默认下载只在临时工作目录执行。列表、搜索、传输摘要和速率的文本单位使用 `KB`、`MB`、`GB` 等，按 1024 进制换算，速率带 `/s`。文本上传和下载时检查剩余时间在进度框右侧对齐，速率变化时位置稳定。目录内切换文件或创建子目录时进度框保持可见。成功后核对一行摘要、实际落点、大小、耗时及目录文件数。云端自动改名时以回执和清单为准。

## 阶段 2 · 列表、分页与搜索

上传 `"$FIX/paged"` 到 `"$CLOUD/s02"`，核对清单后设 `PAGE="$CLOUD/s02/paged"`。夹具根含 121 个文件和 2 个目录，`child` 另含 121 个文件，`empty` 为空。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 2.1 | `c139 ls -p 1 -s 50 -o "$LOCAL/logs/ls-page1.json" "$PAGE"` | 0。stdout 为文本，终端标题含“123 项”和“第 1/3 页”，末列为名称。导出 JSON 的 `path` 为 `$PAGE`，`total=123`，含 50 项。只请求一次 `/file/search`，通过 `totalCount` 获取总数，路径解析另计。每项 `path` 为 `$PAGE` 下的完整条目路径。 |
| 2.2 | 用不同输出文件查询第 2、3 页，仍用 `-s 50`。 | 0。分别 50、23 项。在每个服务端分页均按请求大小返回时分别调用 2、3 次 `/file/search`，收齐即停。列表稳定时，三页无重复，并集等于夹具根清单。按集合比较，避免假定某个文件必定在某页。 |
| 2.3 | `c139 ls -R "$PAGE" -o "$LOCAL/logs/ls-tree.json"` | 0。终端按目录分组。重定向文本按制表符分隔大小、北京时间和完整路径，目录路径以 `/` 结尾。JSON 为含 `path/total/items` 的目录对象数组，包括 `empty`。242 个文件各出现一次。使用递归 `/file/search`，每页 100 项时共 3 页，无逐目录读取。 |
| 2.4 | 在 2.3 的命令加 `-p 2 -s 1`，写到另一文件。 | 0。递归模式忽略两个分页选项，结果与 2.3 相同，`child` 的 121 个文件齐全。 |
| 2.5 | 普通 `ls -o` 查询 `"$PAGE/empty"`。 | 0。终端显示目录路径和“目录为空”，重定向时 stdout 为空。导出 JSON 为对象，`total=0`、`items=[]`。 |
| 2.6 | `c139 ls "$CLOUD/s02/not-created"` | 1。报告远程目录不存在并显示完整路径。搜索范围缺失时也要标明远程搜索目录。 |
| 2.7 | `c139 -v debug ls "$PAGE"`。 | 0。终端和文件均有调试日志，输出省略 Token 和签名链接。 |
| 2.8 | 在列表稳定时对同一页分别运行 `--format json` 和 `--format ndjson`，另运行递归 NDJSON。每次用独立 stdout、stderr 文件及 `-o` 路径。 | 均为 0。分页 JSON 单行且与导出对象相等。分页 NDJSON 的 `list_entry.entry.path` 与分页导出中的 `items[].path` 一致。递归 NDJSON 的目录和条目集合与递归导出一致，包含空目录。 |
| 2.9 | `c139 ls --format json -p 4 -s 50 "$PAGE"`，去掉 `--format json` 在终端重查。 | 均为 0。越过末页仍有 `total=123`，`items=[]`。终端显示“第 4 页为空，共 123 项”。 |
| 2.10 | 在本轮子树中新建目录并上传小文件，分别记录两次操作前后的 UTC 时刻。各自在父目录用 `ls --format json` 按完整路径和类型定位条目。 | 两项 `modified` 均须为有效 UTC 时间，精确到秒。按下方规则核对操作窗口与服务端时间。 |

2.10 对目录和文件分别判定。先将本机操作起止时间截断到秒，窗口含两端。窗口内可通过初查，窗口外只触发复核，不设固定秒数的失败阈值。复核时只读取同一条目的原始 `updatedAt`，显式时区按其偏移换算，无偏移的旧格式按北京时间解读。转为 UTC 后截去小数秒，与 `modified` 逐秒比较。只要取得原值就以此比较为准，一致则通过并记录窗口外的偏差，不一致则失败。窗口外无法取得或解析原值时标为未验证。核对期间条目有变化时先重新只读查询，禁止重放写操作。不保存其他条目、凭据或签名链接。

普通列表、递归列表和搜索的文本按北京时间（UTC+8）显示修改时间，JSON、NDJSON 和导出文件按 UTC 输出，均精确到秒。核对所有格式中均无缩略图签名地址。带时区偏移、无偏移的北京时间旧格式和缺失字段的断言见[离线用例 13.17](offline.md#结构化输出)。分页参数、递归上限与导出失败见离线用例 13.2。

递归结果使用目录对象的 `path` 和每项的 `items[].path`，分别换算成相对 `PAGE` 的路径，再与夹具清单比对路径、名称、类型和大小。结构化输出的目录条目路径省略末尾的 `/`。哈希用下载结果核对。

### 目录内搜索

只在本轮子树内运行。新上传内容可能延迟进入搜索索引，先按真实测试环境的轮询规则只读核对，未收敛时记录实测数量，不重复上传。每次成功搜索预期有一次路由查询和一次 `/SearchFile` 请求，目录解析另计。搜索范围缺失时仍查路由，目录解析失败后不发 `/SearchFile`。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 2.11 | `c139 search --format json -o "$LOCAL/logs/search.json" page-047.txt "$PAGE"` | 0。单行 JSON 与导出相等，`path` 是起点，`page=1`、`page_size=100`、`total=2`。按 `items[].path` 检查唯一性，保留根和 `child` 下的两个同名文件。分别用完整路径下载并核对哈希。 |
| 2.12 | `c139 search --format ndjson -p 2 -s 1 page-047.txt "$PAGE"` | 0。生命周期之间为一个 `search_page`（总数 2）和一个 `search_entry`，`entry.path` 属于 2.11 的结果。 |
| 2.13 | `c139 search --format json page-047.txt "$PAGE/empty"`，再分别用文本和 NDJSON 重查。 | 均为 0。总数 0，`items=[]`。文本终端显示“🔎 未找到匹配项”。NDJSON 在开始和结束之间只有一个 `search_page`，`total=0`。对 `"$PAGE/not-created"` 搜索时为 1，stderr 标出远程搜索目录，不回显关键词，不发搜索请求。 |

## 阶段 3 · 单文件目标路径、上传目录、空目录和重名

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
| 3.8 | 建好 `"$UP/file-conflict"`，将 `"$FIX/tree-as-file/tree"` 上传到其中。再上传 `"$FIX/tree"` 到同一目录，各试一次默认和 `--force`。 | 首次 0，两个目录上传均为 1。普通文件 `tree` 及目录清单不变。 |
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

分片大小、末片内容、秒传确认字段、目录创建失败与逐文件失败由离线用例 13.5、13.9、13.12 确定性验证。交互终端检查见[离线用例 13.23](offline.md#终端进度)。

## 阶段 4 · 上传结果的内容基线

| 用例 | 操作与预期 |
| --- | --- |
| 4.1 | `c139 ls -R "$CLOUD/s03" -o "$LOCAL/logs/upload-baseline.json"`。确认目标层级、类型、空目录和新名称。 |
| 4.2 | 把 3.1、3.2、3.4 的结果分别下载到新路径。逐一与 `tree` 的本地清单比较。 |
| 4.3 | 比对所有冲突用例的前后清单，确认失败后原内容保留，强制上传后能找到新内容。新对象都记入台账。 |

## 阶段 5 · 下载与本地冲突

上传 `"$FIX/tree"` 到 `"$CLOUD/s05"` 并核对清单。令 `DLSRC="$CLOUD/s05/tree"` 和 `DL="$LOCAL/downloads"`。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 5.1 | `c139 download "$DLSRC/root.txt" "$DL/renamed-file.txt"` | 0。新文件的 SHA-256 与夹具一致。 |
| 5.2 | 在独立临时工作子目录执行 `c139 download "$DLSRC/root.txt"`。 | 0。写入同名文件，内容一致。 |
| 5.3 | `c139 download -r "$DLSRC" "$DL/new-tree"`，目标尚不存在。 | 0。内容直接写入 `new-tree`，清单一致。 |
| 5.4 | 建好空目录 `"$DL/existing"` 后下载目录到该路径。 | 0。结果在 `existing/tree`，清单一致。 |
| 5.5 | 下载目录到尚不存在的 `"$DL/trailing/"`。 | 0。结果在 `trailing/tree`，清单一致。 |
| 5.6 | 下载不存在的远端文件到 `"$DL/missing.bin"`。 | 1。标明缺失的远程源路径，目标文件未创建。 |
| 5.7 | 尝试下载 `"$DLSRC"` 到新路径，另用 `-r` 下载到另一个新路径。 | 前者 1，stderr 标明远程源路径并提示 `-r / --recursive`，不创建目标。后者 0 且完整清单一致。 |
| 5.8 | `c139 download -r "$DLSRC/empty" "$DL/empty-new"` | 0。目标是空目录，文本回执只列下载完成和实际目标路径。 |
| 5.9 | 分别用普通文件占住目标 `"$DL/conflict-new"` 和递归目标中的 `"$DL/conflict-parent/tree/empty"`，再下载到 `conflict-new` 和已存在的 `conflict-parent`。 | 均为 1。写入前拒绝冲突，原文件和全部清单不变。 |
| 5.10 | 将 `root.txt` 分别下载到缺少父目录的 `"$DL/new-parent/renamed.txt"` 和以斜杠结尾的 `"$DL/new-output/"`。 | 0。创建各自父目录，结果分别是 `renamed.txt` 与 `new-output/root.txt`，SHA-256 一致。 |
| 5.11 | 在 `"$DL/replace.txt"` 写入与源不同的字节，再执行 `c139 download "$DLSRC/root.txt" "$DL/replace.txt"`。 | 0。原文件被完整替换，大小及 SHA-256 与源一致。中途失败和停止后续下载见离线用例 13.8。 |
| 5.12 | 在空工作目录执行 `REQUEST_LIMITS='/file/getDownloadUrl=1 cdn_download=0' c139 download --get-url "$DLSRC/root.txt"`，分别用默认文本、`--format json` 和 `--format ndjson` 验证。仅在内存中检查 stdout，不回显或归档直链。 | 各返回 0。文本只有一行 URL，结构化结果见 13.19a。每次获取一次直链，不请求文件内容，无下载文件、传输进度或完成摘要。日志不含签名。 |
| 5.12a | 将 `"$DLSRC/root.txt"` 下载到已写入测试内容的本地普通文件，再加 `--overwrite` 下载到同一文件。 | 首次返回 1，保留测试内容且无正文请求。第二次返回 0，文件内容与源一致。 |
| 5.13 | `EXPECTED_EXIT=1 REQUEST_LIMITS='/file/getDownloadUrl=0 cdn_download=0' c139 download --get-url "$DLSRC"` | 1。stdout 为空，stderr 提示目标不是文件，不建议加 `-r`，不创建本地目录。 |
