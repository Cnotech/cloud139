# 1.8 · 账号云空间（只读）

单测容量时使用独立配置和本轮日志目录，完成 1.1、执行 1.2 后直接查询，无需创建或清理云端目录。用例 1.8.text 让 stdout 连接终端，核对框内首行显示 🧑 和当前登录用户名，手机号中间四位为星号，下一行的进度条表示已使用容量占比。总容量为零时不画进度条。核对日志并按 12.4、12.5 收尾。

```bash
export REQUEST_LIMITS="/user/status/query=1 /user/disk/quota/detail=1 /file/list=0"
CASE_ID=1.8.text c139 quota
CASE_ID=1.8.json c139 quota --format json
CASE_ID=1.8.ndjson c139 --format ndjson quota
unset REQUEST_LIMITS
```

三次均返回 0。进度条下方显示 `已使用…GB` 和总量。总容量超过 1 TB 时显示 `总量…TB`，否则显示 `总量…GB`。标签、数值和单位之间没有空格。按 1024 进制换算并与 JSON 字节数核对。总容量为零时使用率为“不可用”。JSON 只有一行，三个非负整数字段满足 `totalBytes = usedBytes + freeBytes`，按 MiB 换算成字节。NDJSON 依次为 `command_started`、`result`、`command_finished`，中间事件的 `result` 使用相同结构。每次独立进程各请求一次账号状态与容量详情，不列目录。凭据续期单独统计。日志不含账号标识或凭据。
