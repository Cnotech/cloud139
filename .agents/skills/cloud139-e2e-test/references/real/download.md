# 阶段 5 · 下载与本地冲突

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
| 5.9 | 分别用普通文件占住目标 `"$DL/conflict-new"` 和递归目标中的 `"$DL/conflict-parent/tree/empty"`，再下载到 `conflict-new` 和已存在的 `conflict-parent`。 | 均为 1。写入前拒绝冲突，指出实际冲突的本地路径及已有文件，建议改名或更换下载目标目录，不提示使用 `--overwrite`。原文件和全部清单不变。 |
| 5.10 | 将 `root.txt` 分别下载到缺少父目录的 `"$DL/new-parent/renamed.txt"` 和以斜杠结尾的 `"$DL/new-output/"`。 | 0。创建各自父目录，结果分别是 `renamed.txt` 与 `new-output/root.txt`，SHA-256 一致。 |
| 5.11 | 在 `"$DL/replace.txt"` 写入与源不同的字节，再执行 `c139 download --overwrite "$DLSRC/root.txt" "$DL/replace.txt"`。 | 0。原文件被完整替换，大小及 SHA-256 与源一致。中途失败和停止后续下载见离线用例 13.8。 |
| 5.12 | 在空工作目录执行 `REQUEST_LIMITS='/file/getDownloadUrl=1 cdn_download=0' c139 download --get-url "$DLSRC/root.txt"`，分别用默认文本、`--format json` 和 `--format ndjson` 验证。仅在内存中检查 stdout，不回显或归档直链。 | 各返回 0。文本只有一行 URL，结构化结果见 13.19a。每次获取一次直链，不请求文件内容，无下载文件、传输进度或完成摘要。日志不含签名。 |
| 5.12a | 将 `"$DLSRC/root.txt"` 下载到已写入测试内容的本地普通文件，再加 `--overwrite` 下载到同一文件。 | 首次设置 `EXPECTED_EXIT=1 REQUEST_LIMITS='/file/getDownloadUrl=1 cdn_download=0'`，返回 1，保留测试内容，最多取址一次且无正文请求。第二次返回 0，文件内容与源一致。 |
| 5.13 | `EXPECTED_EXIT=1 REQUEST_LIMITS='/file/getDownloadUrl=0 cdn_download=0' c139 download --get-url "$DLSRC"` | 1。stdout 为空，stderr 提示目标不是文件，不建议加 `-r`，不创建本地目录。 |
