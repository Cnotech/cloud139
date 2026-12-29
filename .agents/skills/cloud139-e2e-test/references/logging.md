# 请求记录与耗时

## 日志收集与分析

用例表里的 `c139` 命令继承当前用例的 `CASE_ID`。被测命令登记 `PURPOSE=case`，准备、轮询、核验和清理分别登记 `PURPOSE=setup/poll/verify/cleanup`。例如，用来测试分页的 `ls` 是被测命令，用来确认上传结果的 `ls` 是核验。预期失败的命令登记 `EXPECTED_EXIT`，例如 `CASE_ID=2.6 EXPECTED_EXIT=1 c139 ls "$CLOUD/s02/not-created"`。自定义运行器也调用 `node request_logs.mjs run`，使用同一个 `LOG_DIR`。运行器登记用例、用途、命令名、退出码和请求预算，保留 CLI 的 stdout 和 stderr。

仅明确预期 Clap 在日志初始化前拒绝的调用设置 `EXPECTED_EXIT=2 EXPECT_CLAP_ERROR=1`（运行器 `--expected-exit 2 --expect-clap-error`）。运行器转发 stderr 并识别 error 和 Usage，任务另核对具体原因、无写入和配置不变。不要把同一编号下的其他退出 2 一并豁免。帮助、版本及独立 clean 入口按进程证据核对。

调试构建默认写入工作目录的 `logs/`。手动运行可用 `--log-file ./logs/` 自动建目录并生成新文件。运行器显式指定 `--log-file` 覆盖默认值，在本轮的 `$REPO/logs/cloud139-e2e-*` 中为每条命令分配独立的 `cmd-*/cli.log`，便于按调用统计。传输和同步夹具放在临时工作目录，目录列表等命令输出可保存在 `$LOCAL/logs`。

对 [10.2、10.9、10.12](real/remove.md) 的 `PURPOSE=case` 回收命令，运行器将匹配本次目标的成功行写入 `cmd-*/invocation.json` 的 `rm_stdout`，汇总后也可在 `analysis.json` 的 `invocations` 中核对。分析结果中的 `missing_rm_stdout` 表示缺少成功行，`unexpected_rm_stdout` 表示内容不符。两者均需核查，不能仅凭退出码 0 判定回收成功。其他命令不额外采集终端输出。

根据用例的路径层级、分页和实际读写步骤预先登记请求上限。包装器通过 `REQUEST_LIMITS` 接收以空格分隔的 `ENDPOINT=N` 或 `PHASE:ENDPOINT=N`。例如，`execute:/file/list=0` 限制未变化校验的执行阶段，`/file/batchCopy=1` 限制一次批量复制的写请求。命令内部的 `/task/get` 属于只读查询，计入被测命令的请求量，单独统计，不能计入批量写请求次数。自定义运行器可重复传 `--request-limit`。

等所有阶段的 CLI 调用结束，包括清理与最后一次轮询，再运行汇总脚本。

```bash
node "$REQUEST_LOGS" analyze --directory "$LOG_DIR"
```

脚本将全部命令日志写入 `combined.log`，并在 `analysis.json` 中只分析 `PURPOSE=case`。报告前核对台账和日志覆盖。对每条被测命令，优先核对各端点的请求总数与预算，检查逐文件重复列举、重复写入和异常重试。没有预设预算时，按用例的目录分页、路径解析和写入前后复核逐项解释请求。将预期拒绝、已恢复的重试和异常分开。P95 和每秒峰值辅助定位，服务端限流以 HTTP 429 等实际证据确认。

交互服务的列表请求按开始事件上的 phase 和 direction 分组。request_dropped 表示本地提前结束等待，须结合会话退出或取消操作核对，不能据此判断远端写入结果。强杀进程时可能缺少结束事件。

报告写明本轮日志目录、日志覆盖、发现及判定依据。脱敏后的 `combined.log` 和 `analysis.json` 保留在本轮日志目录，归档前检查凭据或签名链接。

## 耗时对照

- 两轮固定待测提交、二进制、用例范围、夹具和验证规则，分别分配新的 UUID 根和临时目录。构建和预检单独计时。整轮从初始化开始计到清理与归档结束，离线测试的排程保持相同。
- 计时写入独立的 `.log`，并行任务每次追加一条完整 JSON。每个阶段、用例、轮询和 CLI 调用记录同一步骤 ID 的 UTC 开始、结束时间，结束时另记单调时钟耗时、结果和适用的退出码。发布前检查计时日志不含凭据、签名链接和原始登录参数。
- 对照两轮各阶段与整轮耗时、用例结果、各用途的 CLI 调用量、实际限流和清理结果。比较整轮实际耗时，并行阶段的耗时之和用于排查各阶段工作量。
