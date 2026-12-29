# 个人云搜索协议与验证

命令用法、下载示例和输出字段见[个人云搜索](../cli.md#search)。

## 网页实测

网页行为来自用 ego 对[移动云盘网页版](https://yun.139.com/)「我的文件 → 全部」的只读实测。以下示例使用虚构路径。

| 操作 | 观察 | 对设计的影响 |
| --- | --- | --- |
| 全盘搜索 `page`，滚动到底 | 第一次为 1–100，共 169 条。第二次为 101–200，返回 69 条，总数仍为 169 | 服务端提供总数，可直接请求指定区间 |
| 改搜 `PAGE`，再搜索中文片段 | 大写查询同样命中 169 条，首页可见小写名称。中文片段能匹配目录 | 由服务端判断匹配，客户端不转小写或再次过滤 |
| 搜索同一完整文件名 | 命中两个不同父目录下的同名文件 | 逐条保留，不能按名称去重 |
| 进入命中目录，搜索 `page` | 返回 168 条，包含直接和更深层的文件。原先匹配的起始目录自身不在结果中 | 对非根目录传一个目录 ID，无需遍历子树 |
| 在空目录搜索全盘有结果的词 | 成功返回 0 条 | 目录限制由服务端执行，找不到目录时不能退回全盘搜索 |
| 在同一目录分别搜索 `.txt` 和两端各带两个空格的 `  .txt  ` | 分别命中 168 条和 0 条，请求中保留空格 | 校验时可判断全空白，提交时保留原文 |

网页显示文件名、修改时间、大小和所属文件夹。搜索结果中的目录修改时间曾与目录列表显示的时间不同。搜索结果仅用于定位，后续操作仍按各自的路径和冲突规则执行。

网页文档分类页有 DOC、XLS、PPT、PDF 标签，关键词结果页未见对应筛选。只过滤当前页会让条数和总数产生歧义。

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

## 实现边界

1. **CLI** 在 [cli.rs](../../packages/cli/src/cli.rs) 增加 `Commands::Search(SearchArgs)` 和命令名。在 [commands/mod.rs](../../packages/cli/src/commands/mod.rs) 中于 `client.await` 前调用 `commands/search.rs` 的参数检查。复用现有配置选择和续期写回。在 [logger/file.rs](../../packages/cli/src/logger/file.rs) 将 `-o` 纳入日志路径冲突检查。由 `presentation/output/search.rs` 负责展示和导出。
2. **库入口** 在 `instance/search.rs` 提供 `PersonalDrive::search(keyword, scope)` 和 `search_with_options(keyword, scope, options)`，均为异步方法，返回 `Result<SearchPage, ClientError>`。从 `cloud139::search` 导入 `SearchOptions { page, page_size }`、`SearchPage { path, total, items }`、`SearchEntry { path, name, kind, size, modified }`。非根目录的 `scope` 接受路径、带路径的 `&Entry` 或 `EntryRef::Located`。沿用 `EntryKind`。提供共用参数校验，直接调用库同样需校验。
3. **服务层** 在 `services/search.rs` 复用已校验的 `PersonalConfig`，仅支持 `personal_new`。[按路径](../../packages/lib/src/client/api/personal/listing.rs) 查找目录时逐级解析。同时提供 ID 时核实目录身份，仅提供非根 ID 时在本地拒绝。使用目录完整路径校验搜索结果。根目录跳过路径解析。一次只请求一页，无需逐条补查父目录。
4. **协议层** 在 [route.rs](../../packages/lib/src/client/api/route.rs) 复用路由查询，一次提取 `search` 和需要时的 `personal`。已配置的 `personal_cloud_host` 只用于目录解析。首版无需改配置文件，缺少搜索路由时明确报错。新增 `client/api/search.rs` 和 `models/search.rs`，复用 [signed_post](../../packages/lib/src/client/http.rs) 与签名头构造逻辑，按搜索接口的顶层字段单独解码。请求日志只记固定端点和计数，省略关键词、账号、凭据和原始报文。

## 验证

使用 `cargo test --locked --offline --workspace search` 检查分页、路径、响应异常和文本渲染。使用 `cargo test --locked --offline -p cloud139-cli --test storage_support_test` 检查配置和续期前的参数校验。终端或管道不影响 JSON 与 NDJSON 的字段。

网页实测的分页窗口为 100 条。实际账号的路由、签名、非默认分页窗口、越界页响应、索引更新延迟和时间解析可按[搜索回归用例](../../.agents/skills/cloud139-e2e-test/references/real/list-search.md#目录内搜索)复核。
