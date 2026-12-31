# 个人云分享协议与验证方法

本页记录网页版与现有库的接入边界。[分享规格](../specs/share.md)定义产品行为，[验证记录](../specs/share-validation.md)列出实际样本和证据范围。文中接口均为 POST。示例只保留字段名和占位符。

## 路由与认证

| 用途 | 定位依据 | 观测结果 |
| --- | --- | --- |
| 管理发出、收到及取消 | 网页主站 `https://yun.139.com/orchestration/personalCloud-rebuild/outlink/v1.0/` | 路径后接 `getOutLinkList` 或 `delOutLink` |
| 创建、提取、下载及转存 | `/user/route/qryRoutePolicy` 的 `data.routePolicyList[]` | 本账号 `modName=shared` 的 `httpsUrl` 以 `/yun-share` 结尾，与实际创建请求前缀一致。保留路径，避免重复拼接 |
| 核对个人云目标 | 同一路由响应中的 `personal` | 本账号路径为 `/hcy`。不要用它拼分享接口，也不要选 `shareGroup` |

复用[路由查询](../../packages/lib/src/client/api/route.rs)与[路由模型](../../packages/lib/src/models/route.rs)，按账号隔离、校验受信任 HTTPS 服务地址。禁止从输入链接中获取 API 主机，禁止向任意重定向地址附带账号凭据。不要硬编码实测分区。

**网页观察。** 本次同一登录会话内，文件列表、创建、分享列表、提取和下载请求的 Authorization 值一致。仅在内存中比对，未记录值。五类请求均有 Basic 认证、三段式 `mcloud-sign`、`x-yun-module-type=100` 和 `x-yun-api-version=v1`。创建、管理的请求和回执可直接解析为 JSON。接收页 `getOutLinkInfoV6` 的请求和响应在本次观测中均不能直接按 JSON 解析，即使请求头声明 JSON。

**独立验证。** 使用[现有请求头](../../packages/lib/src/client/api/headers.rs)和 [signed_post](../../packages/lib/src/client/http.rs)，将包装后的 JSON 交由库签名发送。相对路径作为静态请求追踪标签使用。管理列表、创建、General、Info V6 和取消都能接收并返回 JSON，无需移植网页报文封装或导入浏览器会话。[实测记录](../specs/share-validation.md#独立客户端实测)覆盖一个分区。仅在创建上额外设置 `x-yun-userdomainid: enabled`，这里是字面开关，正文的 `userDomainId` 则使用 [account_domain](../../packages/lib/src/instance/quota.rs) 返回的账号域。缺少该头时本次创建返回 `200000401`，不据此对其他接口归类为登录过期。

**业务结果。** 外层 `success=true` 也可能失败。先检查 HTTP、解码和外层 `code`，管理接口再检查 `data.result.resultCode`，shared 接口检查顶层 `resultCode`。本次成功码都是字符串 `"0"`。失败时 `data` 可能为空，应先提取外层业务码。缺必要字段或结果矛盾时按协议异常处理，写请求可能已提交时保留未确认状态。不要输出原始响应。

## 发出与管理

| 操作 | 请求 | 结果与约束 |
| --- | --- | --- |
| 创建 | `shared` 下 `/richlifeApp/devapp/IOutLink/getOutLink`，`getOutLinkReq` 含 `coIDLst.item`（文件 ID）、`caIDLst.item`（目录 ID）、`userDomainId`、`commonAccountInfo` | 两个数组都发送，未选的一类为空。实测单文件 ID 与个人云列表 `fileId` 一致，混选为各一个 ID。多项一次提交 |
| 有效期与提取 | `periodUnit=1`，长期省略 `period`，1 天和 7 天分别传整数 1 和 7。默认传 `passwdAutoFill=0`（需要提取码），勾选「无需提取码」时传 `passwdAutoFill=1` | 实测两种模式均为 `encrypt=1`。无需提取码时云端仍可能返回 `passwd` |
| 创建回执 | `data.getOutLinkResSet[]` | 核对 `linkID`、`linkUrl`、`passwd`、`autoFillPasswdLink`、`firstFileName`、`fileCount`。独立双选样本的计数为 1。唯一回执还需回读分享根，对比类型和 ID，不能以名称或计数判断范围 |
| 管理列表 | `getOutLinkList`，请求包装名为 `getOutLinkLstReq`。`qryType=1` 发出、`2` 收到，网页首屏 `needSetAccount=true`、`srt=1`、`srtDr=0`、`bNum=1`、`eNum=100`，含 `commonAccountInfo` | `data.getOutLinkLstRes.count` 为字符串，条目在 `outLinks[]`。网页实现使用 1 起算闭区间，已加载数小于总数时下一段为 101–200。单项窗口已实测。越界可能返回空页及计数 0，不能覆盖先前读到的总数。排序枚举含义待核实 |
| 发出条目 | 按 `linkID` 匹配，`lkName` 仅供显示 | `url`、`passwd` 与创建回执一致。实测列表未返回 `passwdAutoFill`。时间 `ctTime`、`expireTime` 形如 `yyyyMMddHHmmss`，长期到期时间为数组条目内的空字符串。计数分别为 `dlTimes`、`svTimes`、`brwTimes`。网页将 `isOutLinkInvalid=1` 与过期分别判断 |
| 取消 | `delOutLink`，`delOutLinkReq.linkIDs` 为非空数组，含 `commonAccountInfo` | 实测 1、2、3 个 ID。检查外层结果及 `data.result`，重新读取发出列表，不能凭当前页缺项断定全部取消。未验证原子性或批量上限 |

独立创建的请求示例使用虚构值。`commonAccountInfo` 同样用于管理请求。本次未验证减少字段的效果。

```json
{
  "getOutLinkReq": {
    "linkType": 0, "subLinkType": 0, "encrypt": 1, "pubType": 1,
    "coIDLst": {"item": []}, "caIDLst": {"item": ["folder-a", "folder-b"]},
    "dedicatedName": "a", "period": 1, "periodUnit": 1,
    "viewerLst": {}, "userDomainId": "<domain>",
    "extInfo": {"isWatermark": 0, "shareChannel": "3001"},
    "passwdAutoFill": 0,
    "commonAccountInfo": {"account": "<account>", "accountType": 1}
  }
}
```

移动云盘网页创建时的「自动填充提取码」对应 cloud139 的[「无需提取码」](../specs/share.md#无需提取码)。[访客对照](../specs/share-validation.md#独立客户端实测)验证了接收者可以提交空码。保留云端原字段名和取值。创建回执缺少 `passwdAutoFill` 时采用本次选择，重新查询时缺少该字段则提取方式未知。

管理页前端在 `encrypt=1` 且 `pubType!=2` 时复制提取码。不能从复制按钮、URL 形状或 `passwd` 是否有值推断提取方式。网页另有「退出分享」及指定好友分支，尚无对应收到记录可供验证。

## 按链接访问

两种实测地址均使用同一分享标识。旧地址 `https://caiyun.139.com/w/i/<id>` 在浏览器中落到 `https://yun.139.com/shareweb/#/w/i/<id>`。后者的标识位于 URL 片段。解析时保留大小写，不需要先跟随跳转。

在 `shared` 路由下使用 `/richlifeApp/devapp/IOutLink/` 前缀。以下为独立验证的两种请求体，字段值已替换。General 可用于检查链接状态，不能仅根据 `data.isPasswd` 判定是否需要提取码。

```json
{
  "getOutLinkGeneralReq": {"account": "<account>", "linkID": "<share-id>"}
}
```

```json
{
  "getOutLinkInfoReq": {
    "account": "<account>", "linkID": "<share-id>", "passwd": "<code>",
    "pCaID": "root", "caSrt": 1, "coSrt": 1, "srtDr": 0,
    "bNum": 1, "eNum": 200
  }
}
```

- `getOutLinkInfoV6` 以空字符串表示未提供提取码。子目录使用当前分享的 `caID`。三个外部样本中 `data.password` 与输入相同，后续请求携带原码成功。返回值仍按敏感字段处理，不能假定始终是四位明文。
- 元数据取 `data.lkName/ctTime/expireTime`。目录读取 `caLst[].caID/caName/udTime`，文件读取 `coLst[].coID/coName/coSize/udTime`，样本大小为数值，修改时间为 14 位字符串。空集合可为 null。不要直接转发带缩略图、下载地址和账号字段的原始条目。
- `caLength/coLength` 为字符串，本次等于本页对应条目数。`nodNum` 不能用作直属项总数。窗口按 1 起算闭区间推进，网页窗口 200。Socket 越界小窗口会重复末项。[分页设计](../specs/share.md#通过链接查看)按连续窗口切片，核对 `nextPageCursor`、实际条目和重复身份。没有验证非空的 201–400 窗口。
- 实测 Info 返回 `9188` 时，无输入对应需要提取码，已经提交则为提取码错误。受控撤销后 General 和 Info 均返回 `200000727`。这两个映射限分享访问接口。网页分支另有 `02080301` 需码、`02080306` 错码、`02080304` 过期、`02080305` 已取消，尚无独立样本。原样保留前导零，未知失败不得触发提取码循环。

访问失败时，若缺少可确认的权限业务码，客户端仅对明确的拒绝或安全验证提示做精确匹配。相关分支已用模拟响应验证，真实指定好友的提示和错误码仍待核对。未知失败统一停止访问，不回显云端正文。

## 下载与转存

单项请求的资源路径来自 Info 条目的 `path`，不能用展示路径或 `coID`、`caID` 代替。下载使用 `dlFromOutLinkReqV3` 的 `account`、`linkID` 和 `coIDLst.item`，从回执取 `redrUrl`。仅向可信 HTTPS 下载域名发起无认证 GET，不跟随重定向。下载主机返回 401、403 或 410 时重新取址一次。字节数及可用的 SHA-256 校验通过后才发布临时文件。

独立转存用 General 的 `getOutLinkGeneralResp.outLinkGeneral[0].ownerUserId`。创建任务的 `taskInfo` 分开传 `contentInfoList` 和 `catalogInfoList`，目标为个人云目录 ID 和名称。回执取 `taskID`，查询时同时提交账号。单项实测 `batchOprTask.taskStatus=2`、`contentList.idRspInfo[0].reason=0000`，以 `rstId` 核对新对象。任务号只供后台查询，不向终端暴露。

- 分享内单文件下载观察到 `/richlifeApp/devapp/IOutLink/dlFromOutLinkV3`，随后实际下载文件。临时地址、请求正文、链接参数均不得记录。下载校验应比较最终文件，不能仅凭获取地址成功或浏览器导航事件判断。
- 选择目标目录并确认后，网页依次请求 `/subscribe/outLink/subOutLink`、`/richlifeApp/devapp/IBatchOprTask/createOuterLinkBatchOprTask`、同目录 `queryBatchOprTaskDetail`。前者会改变订阅状态，已在网页验证。取消本次订阅调用 `/subscribe/outLink/cancelSubOutLinkList`。
- cloud139 不应附带订阅操作。转存独立验收时，在原本未订阅和已订阅两种状态下分别验证，仅提交转存任务并轮询，回读目标和订阅状态。无法独立完成时保留限制，不以先订阅再取消作为实现。结果未知时优先查询已有任务和目标，不补发写入。

## 复核方法

1. 从 [Edgeless 下载页](https://home.edgeless.top/#download)选择「网盘分享」，按「插件包」「主题资源包」「其他」分别取对应链接与公开提取码。只记录标签、形状、响应摘要与数量。公开样本只用于正常访问，错误输入与过期场景用自有测试分享。
2. 用已登录的非分享者账号依次核实根、下一层、再下一层与返回上级，等待加载结束再读数量。对比发出与收到列表，不将普通浏览当成指定分享。
3. 按 [真实云盘隔离与清理](../../.agents/skills/cloud139-e2e-test/references/real-run.md)使用独立目录。执行写入前记录原始订阅和所选范围，只使用小型公开数据文件。用转存后的新列表核对落点、大小和可用的内容哈希，和下载文件独立比对，不运行下载物。
4. 仅撤销本轮新建的分享 ID，恢复本轮引起的订阅变化，将临时目录移入回收站，清理本地测试副本并重新读取原始目录和分享列表。回归使用脱敏、可重复的自有样本，不依赖第三方链接持续在线。
