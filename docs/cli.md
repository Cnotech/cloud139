# cloud139 命令参考

[快速开始](../README.md#快速开始) · [全局选项](../README.md#全局选项) · [配置文件](../README.md#配置文件)

## login

选择扫码或 Token 登录，两种方式不能同时使用。CLI 获取个人云路由并读取根目录校验凭据，成功后才保存配置。默认优先更新当前目录已有的配置，否则写入用户目录。无法确定用户目录或首次创建用户配置失败时，打印警告并尝试在当前目录新建配置。详见[登录说明](../README.md#登录)和[配置文件](../README.md#配置文件)。

```bash
cloud139 login qrcode
cloud139 login -t <TOKEN>
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| `qrcode` | - | 二选一 | 在终端显示二维码，用中国移动云盘 App 或微信扫码并在手机上确认 |
| `--token <TOKEN>` | `-t` | 二选一 | 使用从网页版获取的 Base64 Token，可带 `Basic ` 前缀 |

```bash
# 扫码登录
cloud139 login qrcode

# 使用带 Basic 前缀的 Token 登录
cloud139 login -t "Basic <TOKEN>"

# 为当前目录创建独立配置
cloud139 login qrcode -c ./cloud139rc.toml
```

Token 登录无需交互式终端。扫码登录时，二维码和交互提示写入标准错误，需要连接终端。使用 `--format json` 或 `--format ndjson` 时可单独重定向标准输出。扫码等待最长 5 分钟，约每 2 秒查询一次。窗口过小时请放大后重试，二维码失效或手机端取消后需重新运行命令。取消、超时或验证失败时不改写配置。

## ls

列出云端目录的文件和子目录。文本按北京时间（UTC+8）显示修改时间，JSON、NDJSON 和 `-o` 使用 UTC，均精确到秒，缺失时为空。大小未知时显示为 0。`-R` 会忽略页码和每页数量，读取所有子目录和分页。`-o` 在普通模式下保存单个分页对象，递归模式下保存目录对象数组，包含空目录。

```bash
cloud139 ls [-R] [-p <页码>] [-s <数量>] [-o <输出文件>] [路径]
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 路径 | - | 否 | 远程目录路径，默认 `/` |
| --page | -p | 否 | 页码，默认 1，须大于 0 |
| --page-size | -s | 否 | 每页数量，默认 100，须大于 0 |
| --recursive | -R | 否 | 递归列出全部目录和分页 |
| --output | -o | 否 | 将结果以 JSON 写入指定文件 |

```bash
# 列出根目录
cloud139 ls

# 列出指定目录
cloud139 ls /myfolder

# 分页查看，每页 50 条，查看第 2 页
cloud139 ls -p 2 -s 50 /

# 将结果保存为 JSON 文件
cloud139 ls -o result.json /

# 递归导出目录树
cloud139 ls -R -o tree.json /backup
```

## search

按名称搜索个人云的文件和目录。默认搜索全盘，指定目录时包含各级子目录。每次请求一页，保留服务端顺序，零命中也返回成功。搜索索引可能尚未反映最近的更改。

```bash
cloud139 search [-p <页码>] [-s <每页数量>] [-o <输出文件>] <关键词> [远程目录]
```

| 参数 | 简写 | 必填 | 说明 |
| --- | --- | --- | --- |
| 关键词 | - | 是 | 不能为空或纯空白。使用引号保留空格 |
| 远程目录 | - | 否 | 默认 `/`，必须是已有目录 |
| `--page` | `-p` | 否 | 从 1 开始，默认 1。页码与每页数量的乘积最多为 2147483647 |
| `--page-size` | `-s` | 否 | 每页数量，1 到 100，默认 100 |
| `--output` | `-o` | 否 | 将本页另存为 JSON，覆盖已有输出文件 |

```bash
# 搜索整个个人云
cloud139 search 合同

# 在项目目录内搜索，每页 50 条，取第 2 页
cloud139 search -p 2 -s 50 .pdf /项目

# 导出含空格的关键词对应的第一页
cloud139 search -o matches.json "年度 报告" /归档

# 只提取匹配文件的完整路径
cloud139 search --format json 合同 | jq -r '.items[] | select(.type == "file") | .path'

# 确认云端路径后，下载文件或整个目录
cloud139 download '/项目/甲方/采购合同.pdf' ./下载/
cloud139 download -r '/项目/合同' ./下载/
```

终端末列为完整云端路径，目录末尾显示 `/`。窄屏逐步隐藏时间、大小和边框，保留路径。文本按北京时间（UTC+8）显示修改时间，重定向时每行依次为大小、修改时间和完整路径，字段间用制表符分隔。JSON、NDJSON 和 `-o` 的 `modified` 使用 UTC。JSON 的顶层 `path` 是搜索起点，`items[].path` 是命中条目的完整路径。更多示例见[搜索结果与输出](search.md#结构化输出与错误)。

## upload

上传单个文件或递归上传本地目录到云盘，两种方式都支持零字节文件。目录上传保留空目录，并创建缺失的云端目标目录。单文件上传要求目标目录已存在。

单文件大小上限取决于账号。上传分片连续 90 秒没有进展时会超时。

上传目录时，单个文件失败后仍会处理其余文件，最后汇总成功和失败数量。有文件上传失败时，退出码为 1。创建目录失败会停止上传。

```bash
cloud139 upload [-f] <本地路径> [远程目录]
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 本地路径 | - | 是 | 本地文件或目录。路径末尾加 `/` 表示仅上传目录内容 |
| 远程目录 | - | 否 | 云盘目标目录，默认 `/` |
| --force | -f | 否 | 允许上传同名文件，由云端为新文件分配名称。文件与目录同名时会报错 |

```bash
# 上传文件到根目录
cloud139 upload ./file.txt /

# 上传文件到指定目录
cloud139 upload ./folder/photo.jpg /backup/

# 上传同名文件，由云端为新文件分配名称
cloud139 upload -f ./file.txt /

# 上传目录到 /backup/photos
cloud139 upload ./photos /backup

# 仅将目录内容上传到 /backup
cloud139 upload ./photos/ /backup
```

## download

下载云端文件。使用 `-r` 或 `--recursive` 递归下载目录并保留空目录。目标为已有目录或以 `/` 结尾时，会在目标下追加源名称。下载成功后会替换本地同名可写文件。

```bash
cloud139 download [-r] <远程路径> [本地路径]
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 远程路径 | - | 是 | 云盘文件或目录路径 |
| --recursive | -r | 否 | 递归下载目录 |
| 本地路径 | - | 否 | 默认保存到当前目录下的同名文件或目录。下载云端根目录默认使用 `./download` |

```bash
# 下载文件到当前目录
cloud139 download /file.txt

# 下载文件到指定路径
cloud139 download /folder/photo.jpg ./downloads/

# 将目录下载到 ./downloads/photos
cloud139 download -r /backup/photos ./downloads/
```

## rm

将云盘文件或目录移到回收站。

```bash
cloud139 rm [-r] --yes <路径>
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 路径 | - | 是 | 要删除的文件或目录路径 |
| --yes | -y | 是 | 确认删除 |
| --recursive | -r | 目录必需 | 确认递归删除目录 |

```bash
# 删除文件
cloud139 rm -y /file.txt

# 删除目录
cloud139 rm -r --yes /folder
```

## mkdir

在云盘创建目录。

```bash
cloud139 mkdir [-p] <路径>
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 路径 | - | 是 | 新目录路径，如 `/backup/photos` |
| --parents | -p | 否 | 递归创建父目录。已有目录成功，同名文件报错 |

```bash
# 创建目录
cloud139 mkdir /newfolder

# 递归创建嵌套目录。重复执行成功
cloud139 mkdir -p /parent/child
```

## mv

移动文件或目录。支持多个源路径，目标必须是已有目录。命令成功表示云端已接受任务。

```bash
cloud139 mv [-f] <源路径...> <目标路径>
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 源路径 | - | 是 | 一个或多个源路径，用空格分隔 |
| 目标路径 | - | 是 | 已有的云端目录 |
| --force | -f | 否 | 目标目录已有同名文件时，仍提交移动。涉及目录的同名冲突会报错 |

```bash
# 移动单个文件
cloud139 mv /old.txt /existing-directory/

# 移动多个文件到目录
cloud139 mv /file1.txt /file2.txt /folder/

# 目标目录已有同名文件时仍提交移动
cloud139 mv -f /file.txt /folder/
```

## cp

复制文件或目录。支持多个源路径，目标必须是已有目录。命令成功表示云端已接受任务。

```bash
cloud139 cp [-f] <源路径...> <目标路径>
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 源路径 | - | 是 | 一个或多个源路径，用空格分隔 |
| 目标路径 | - | 是 | 已有的云端目录 |
| --force | -f | 否 | 目标目录已有同名文件时，仍提交复制。涉及目录的同名冲突会报错 |

```bash
# 复制单个文件到指定目录
cloud139 cp /file.txt /backup/

# 复制多个文件到目录
cloud139 cp /file1.txt /file2.txt /backup/

# 目标目录已有同名文件时仍提交复制
cloud139 cp -f /file.txt /backup/
```

## rename

重命名文件或目录。

```bash
cloud139 rename [-f] <源路径> <新名称>
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 源路径 | - | 是 | 源文件或目录路径 |
| 新名称 | - | 是 | 仅填写名称，不含路径 |
| --force | -f | 否 | 新名称已被其他文件使用时，仍提交重命名。涉及目录的同名冲突会报错 |

```bash
# 重命名文件
cloud139 rename /oldname.txt newname.txt

# 重命名目录
cloud139 rename /folder/old newname
```

## sync

在本地和云端之间单向同步目录，也可将本地单个文件同步到云端目录。云端路径使用 `cloud:` 前缀，例如 `cloud:/backup`，云端同步根目录须已存在。从本地同步到云端时，默认跳过同名且同大小的文件，使用 `--verify` 可校验内容。

```bash
cloud139 sync [选项] <源路径> <目标路径>
```

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 源路径 | - | 是 | 本地路径或云端目录 |
| 目标路径 | - | 是 | 本地路径或云端路径 |
| --recursive | -r | 否 | 递归同步子目录，空目录也会同步 |
| --dry-run | -n | 否 | 预览同步计划。扫描前仍可能按需续期凭据 |
| --delete | - | 否 | 源须为目录。同步成功后清理目标中多余的文件和空目录。与 `--verify` 同用时，要求同步范围内至少有一个源文件且只清理文件 |
| --exclude | - | 否 | 排除匹配的路径（glob 模式），可多次指定 |
| --jobs | -j | 否 | 同时传输的文件数，范围 1 到 32。默认 4，校验模式固定为 1 |
| --verify | - | 否 | 仅支持本地到云端，使用 SHA-256 校验内容并修复不一致的文件 |

```bash
# 递归同步到云端
cloud139 sync -r ./backup cloud:/backup

# 预览云端到本地的同步计划
cloud139 sync -r -n cloud:/photos ./photos

# 校验备份内容，更新成功后清理多余文件并保存报告
cloud139 sync -r --verify --delete --format json ./backup cloud:/backup > sync-report.json
```

替换与清理规则、请求级重试范围、退出码和 JSON 报告字段见 [同步与清理](directory-operations.md#同步与清理)。

## 配置字段

扫码或 Token 登录成功后会生成 TOML 配置。文件位置和查找顺序见[配置文件](../README.md#配置文件)。

| 字段 | 含义 |
| --- | --- |
| `authorization` | Base64 凭据，不含 `Basic ` 前缀 |
| `account` | 登录账号 |
| `storage_type` | 仅支持 `personal_new` |
| `custom_upload_part_size` | 分片字节数，默认 `0` 表示自动选择 |
| `personal_cloud_host` | 个人云 API 地址，未指定时自动查询 |
| `refresh_token` | 续期凭据 |
| `token_expire_time` | 凭据到期的 Unix 时间戳，单位为毫秒 |
