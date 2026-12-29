# 阶段 9 · 创建目录

令 `MK="$CLOUD/s09"`。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 9.1 | `c139 mkdir -p "$MK"` 后执行 `c139 mkdir "$MK/single"`。 | 0，显示“已创建目录”，只创建指定目录。 |
| 9.2 | `c139 mkdir -p "$MK/missing/a/b/empty"` | 0，显示“已创建目录”，缺失的父目录齐全，叶目录为空。 |
| 9.3 | 重复 9.2，再以等价路径 `"$MK/missing//a/./b/empty/"` 执行。 | 均为 0，显示“目录已存在”，清单不变，不发起 `/file/create`。 |
| 9.4 | 重复创建 `"$MK/single"`，不带 `-p`。 | 1，目录已存在，清单不变。 |
| 9.5 | 不带 `-p` 创建 `"$MK/not-created/child"`。 | 1，指出缺失的远程父目录 `$MK/not-created` 并提示 `-p`，未创建目录。 |
| 9.6 | 上传 `blocker.bin` 到 `$MK` 后执行 `c139 mkdir -p "$MK/blocker.bin/child"`。 | 1，父路径是文件，哈希不变。 |
| 9.7 | `c139 mkdir -p "$MK/blocker.bin"` | 1，叶路径是文件，清单不变。 |
