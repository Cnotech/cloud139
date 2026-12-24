# 个人云搜索

使用 `cloud139 search <关键词> [远程目录]`。省略目录时搜索整个个人云，指定目录时搜索其所有后代。每次只取一页，保留服务端顺序，输出完整云端路径，方便区分同名文件和继续下载。

网页行为来自用 ego 对[移动云盘网页版](https://yun.139.com/)「我的文件 → 全部」的只读实测。以下示例使用虚构路径。

## 命令

```sh
cloud139 search [-p <页码>] [-s <每页数量>] [-o <输出文件>] <关键词> [远程目录]
```

| 参数 | 简写 | 必填 | 说明 |
| --- | --- | --- | --- |
| 关键词 | - | 是 | 一段文本，包含空格时加引号。拒绝空串和纯空白，其余原样提交 |
| 远程目录 | - | 否 | 默认 `/`。按现有云端路径规则解析，包含各级子目录中的命中项 |
| `--page` | `-p` | 否 | 默认 1，从 1 开始 |
| `--page-size` | `-s` | 否 | 默认 100。CLI 限定为 1 至 100，100 是网页每次取数的数量，服务端上限未知 |
| `--output` | `-o` | 否 | 另存本页的 JSON 对象，标准输出仍由全局 `--format` 控制 |

```sh
# 搜索整个个人云的文件和目录
cloud139 search 合同

# 只搜索项目目录及其子目录
cloud139 search "年度 报告" /项目

# 每页 50 条，将第 2 页另存为 JSON
cloud139 search -p 2 -s 50 -o matches.json .pdf /归档

# 提取本页匹配文件的完整路径
cloud139 search --format json 合同 /项目 | jq -r '.items[] | select(.type == "file") | .path'
```

搜索范围和翻页相互独立，不设 `-R`。首版不做全量导出、内容搜索、正则、通配符、排序或类型过滤。网页文档分类页有 DOC、XLS、PPT、PDF 标签，关键词结果页未见对应筛选。只过滤当前页会让条数和总数产生歧义。

## 网页实测

| 操作 | 观察 | 对设计的影响 |
| --- | --- | --- |
| 全盘搜索 `page`，滚动到底 | 第一次为 1–100，共 169 条。第二次为 101–200，返回 69 条，总数仍为 169 | 服务端提供总数，可直接请求指定区间 |
| 改搜 `PAGE`，再搜索中文片段 | 大写查询同样命中 169 条，首页可见小写名称。中文片段能匹配目录 | 由服务端判断匹配，客户端不转小写或再次过滤 |
| 搜索同一完整文件名 | 命中两个不同父目录下的同名文件 | 逐条保留，不能按名称去重 |
| 进入命中目录，搜索 `page` | 返回 168 条，包含直接和更深层的文件。原先匹配的起始目录自身不在结果中 | 对非根目录传一个目录 ID，无需遍历子树 |
| 在空目录搜索全盘有结果的词 | 成功返回 0 条 | 目录限制由服务端执行，找不到目录时不能退回全盘搜索 |
| 在同一目录分别搜索 `.txt` 和两端各带两个空格的 `  .txt  ` | 分别命中 168 条和 0 条，请求中保留空格 | 校验时可判断全空白，提交时保留原文 |

网页显示文件名、修改时间、大小和所属文件夹。搜索结果中的目录修改时间曾与目录列表显示的时间不同。搜索结果仅用于定位，后续操作仍按各自的路径和冲突规则执行。

## 请求与响应

网页路由缓存中 `modName = "search"` 对应的 `httpsUrl` 已带 `/search`，实测请求为 `POST https://search-njs.yun.139.com/search/SearchFile`。以路由返回的基址追加 `/SearchFile`，域名随路由选择。普通文件列表走另一个模块 `personal`。

下例为目录搜索的脱敏请求。全盘搜索省略 `fullFileIdPath`。虽然字段名包含 Path，网页在多级目录中传的是目标目录的单个 `fileId`，与其直属结果的 `parentFileId` 一致。

```json
{
  "conditions": {
    "type": 0,
    "keyword": "合同",
    "owner": "<当前配置的账号>",
    "fullFileIdPath": "<目标目录 ID>"
  },
  "showInfo": {
    "returnTotalCountFlag": true,
    "sortInfos": [],
    "startNum": 1,
    "stopNum": 100
  }
}
```

- 页码、每页数量均用正整数。闭区间为 `startNum = (page - 1) * page_size + 1`、`stopNum = page * page_size`。按 `i32` 做受检运算，溢出时在续期前报参数错误。
- 成功样本的顶层字段为 `success=true`、`code="0"`、`resultCode=0`、`count`、`total`、`rows`，其中 `data` 和 `pageAfter` 为 `null`。先判断业务状态，保留错误码与原始错误链，再读取本页数组和总数。成功空结果为 `rows=[]`、`count=0`、`total=0`。缺失必要字段或计数矛盾应报协议错误。
- 搜索行的 `type` 是字符串。文件为 `"1"`，其 `namePath` 是父目录，用 `cloud_child_path(namePath, name)` 拼接。目录为 `"2"`，其 `namePath` 已含自身，直接使用。按类型处理，避免同名父子项被误合并。未知类型、无效名称、无法确定的路径或超出指定目录的命中应报错，不猜测路径。检查目录边界时按路径分量比较。
- `updatedAt` 实测为 14 位 `YYYYMMDDhhmmss`，网页显示与该值的年月日时分一致。按库中个人云无时区时间的惯例以 UTC+8 解析，再转 UTC。上线前用同一文件的列表时间确认时区。大小缺失、时间缺失或无效时，库保留 `None`。

## 从搜索结果下载

沿用[控制台输出规范](cli-output.md)的非交互式列表。完整路径放在最后一列，目录以 `/` 标记。终端可突出名称中匹配的片段。用户可以根据父目录区分同名文件，复制路径本身，不包含边框。

```console
$ cloud139 search 合同 /项目
╭─ 🔎 搜索结果 · 3 项 ─────────────────────────╮
│ 大小      云端路径                           │
├──────────────────────────────────────────────┤
│    -   📁 /项目/合同/                        │
│ 8 KB   📄 /项目/甲方/合同.pdf                │
│ 4 KB   📄 /项目/乙方/合同.pdf                │
╰──────────────────────────────────────────────╯
```

命令打印完即退出。将完整路径作为现有 [download](cli.md#download) 命令的第一个位置参数。省略本地路径时保存到当前目录。下载成功后会替换本地同名可写文件，同时保留两份同名文件时需指定不同的本地名称或目录。

```sh
# 下载甲方的合同到当前目录，保存为 ./合同.pdf
cloud139 download "/项目/甲方/合同.pdf"

# 下载乙方的合同并另存为 ./乙方合同.pdf
cloud139 download "/项目/乙方/合同.pdf" "./乙方合同.pdf"

# 下载整个合同目录到 ./downloads/合同/
cloud139 download -r "/项目/合同" ./downloads/
```

下载示例放在 `search --help` 和命令文档里。终端查询有多页时显示当前页码、总页数和匹配总数。零命中显示“🔎 未找到匹配项”，设置 `NO_EMOJI=1` 时省略图标。若服务端成功返回空页且总数大于零，显示空页页码及总数。文本重定向只保留数据行，JSON 路径不追加目录标记。

## 结构化输出与错误

JSON 和 `-o` 共用一个对象。顶层 `path` 是搜索起点，条目 `path` 是可传给其他命令的云端绝对路径。沿用 `ls` 的类型、字节数和 UTC 时间格式，大小未知输出 0，时间未知输出空串。下面是格式化示例。

```json
{
  "path": "/项目",
  "page": 1,
  "page_size": 100,
  "total": 3,
  "items": [
    { "path": "/项目/合同", "name": "合同", "type": "folder", "size": 0, "modified": "" },
    { "path": "/项目/甲方/合同.pdf", "name": "合同.pdf", "type": "file", "size": 8192, "modified": "2026-11-17 12:19:40" },
    { "path": "/项目/乙方/合同.pdf", "name": "合同.pdf", "type": "file", "size": 4096, "modified": "2026-11-16 03:00:00" }
  ]
}
```

NDJSON 沿用 [Console 事件结构](logging.md#标准输出格式)。成功时依次写 `command_started`、一个 `search_page`（JSON 顶层除 `items` 外的字段）、每条一个 `search_entry`（`entry` 为上述条目）、`command_finished`。空页仍写页信息。诊断走 stderr。

| 退出码 | 情形 |
| --- | --- |
| 0 | 成功，含零命中和服务端成功返回的空页 |
| 1 | 配置、路由、网络或业务失败，目录不存在、路径指向文件、响应异常或导出失败 |
| 2 | 缺少关键词、空白关键词、路径非法、分页非法或溢出 |

## 实现边界

1. **CLI** 在 [cli.rs](../packages/cli/src/cli.rs) 增加 `Commands::Search(SearchArgs)` 和命令名。在 [commands/mod.rs](../packages/cli/src/commands/mod.rs) 中于 `client.await` 前调用 `commands/search.rs` 的参数检查。复用现有配置选择和续期写回。在 [logger/file.rs](../packages/cli/src/logger/file.rs) 将 `-o` 纳入日志路径冲突检查。由 `presentation/output/search.rs` 负责展示和导出。
2. **库入口** 在 `instance/search.rs` 提供 `PersonalDrive::search(keyword, scope)` 和 `search_with_options(keyword, scope, options)`，均为异步方法，返回 `Result<SearchPage, ClientError>`。从 `cloud139::search` 导入 `SearchOptions { page, page_size }`、`SearchPage { path, total, items }`、`SearchEntry { path, name, kind, size, modified }`。`scope` 接受路径、`&Entry` 或 `EntryRef::Id`。沿用 `EntryKind`。提供共用参数校验，直接调用库同样需校验。
3. **服务层** 在 `services/search.rs` 复用已校验的 `PersonalConfig`，仅支持 `personal_new`。[按路径](../packages/lib/src/client/api/personal/listing.rs) 查找目录时逐级解析。按 ID 指定范围时[从根目录分页查找](../packages/lib/src/client/api/personal/lookup.rs)，确认类型并获取用于校验搜索结果的完整路径。根目录跳过路径解析。一次只请求一页，无需逐条补查父目录。
4. **协议层** 在 [route.rs](../packages/lib/src/client/api/route.rs) 复用路由查询，一次提取 `search` 和需要时的 `personal`。已配置的 `personal_cloud_host` 只用于目录解析。首版无需改配置文件，缺少搜索路由时明确报错。新增 `client/api/search.rs` 和 `models/search.rs`，复用 [signed_post](../packages/lib/src/client/http.rs) 与签名头构造逻辑，按搜索接口的顶层字段单独解码。请求日志只记固定端点和计数，省略关键词、账号、凭据和原始报文。

## 验证

使用 `cargo test --locked --offline --workspace search` 检查分页、路径、响应异常和文本渲染。使用 `cargo test --locked --offline -p cloud139-cli --test storage_support_test` 检查配置和续期前的参数校验。终端或管道不影响 JSON 与 NDJSON 的字段。

网页实测的分页窗口为 100 条。实际账号的路由、签名、非默认分页窗口、越界页响应、索引更新延迟和时间解析可按[搜索回归用例](../.agents/skills/cloud139-e2e-test/references/transfers.md#目录内搜索)复核。
