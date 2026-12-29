# 覆盖检查与任务回执

## 维护基线

[命令矩阵](../cases/cli.json)中 `@` 指向该命令的代表用例，其他键由长短参数或位置参数、必填标识 `!`、默认值 `=` 与可选值 `|` 组成。全局参数只登记一次。运行 `coverage.mjs check` 时，[覆盖脚本](../scripts/coverage.mjs)调用 [CLI 测试](../../../../packages/cli/src/tests/command_schema_test.rs)取得 Clap 命令树，再与矩阵逐项比对。单独运行 `cargo test` 仅校验命令定义，无需技能目录。修改命令时同步核对帮助、默认分支、互斥与依赖、无效组合、错误输出、数据保护及各平台可观察差异。

[任务表](../cases/tasks.json)定义唯一归属、文档、断言维度、场景和 Node 组。`cases` 由代理逐项执行，`tests` 用终端运行器的测试名首段直接匹配。保留每个原编号，组合场景中的全部步骤和断言都通过才能记通过。1.4 按动作分开，1.7 按格式分开，10.6 由离线 13.1 验证，禁止用真实根目录测试拒绝行为。新场景应尽量拆到可独立判定。跨主体的组合用例列明每一项的实际证据。

## 主代理命令

从仓库根执行，Node.js 22+。真实轮次使用[准备步骤](real-run.md)创建的 LOG_DIR，在登录前生成计划。纯离线在仓库 logs 下用 mktemp 创建新目录，避免沿用上轮回执。以下是不同范围的示例，每轮选择一条 plan。

```bash
COVER=.agents/skills/cloud139-e2e-test/scripts/coverage.mjs
node "$COVER" check
node "$COVER" plan --run-dir "$LOG_DIR"
node "$COVER" plan --scope offline --run-dir "$LOG_DIR"
node "$COVER" plan --scope special --tasks T04 --run-dir "$LOG_DIR"
node "$COVER" plan --scope automation --run-dir "$LOG_DIR"
node "$COVER" plan --scope real --tasks R03,R04 --run-dir "$LOG_DIR"
node "$COVER" plan --scope full --tasks RQ --run-dir "$LOG_DIR"
```

| 范围 | 内容 |
| --- | --- |
| full | 默认，全部 O、T、R 任务，包括真实登录 1.2。指定 R 任务时只缩小真实范围，例如 RQ 只读容量 |
| offline | 用户跳过真实环境或指定离线时，运行全部 O 和 T 任务 |
| cli | O 任务，含 SDK 和脚本 |
| interactive | 当前平台常规 T 任务，含需独立驱动的断言 |
| special | 仅执行显式选择的环境专项。T04 为真实系统拖入，T01 为实际非回环监听与物理跨机。只选一项时按授权限制，其他项注明未运行 |
| automation | 只跑现有 Node 终端自动化，用于校验分组或计时 |
| real | 真实 CLI 和真实交互任务。可用逗号指定子集，自动包含身份准备及匹配的清理 |

`special` 仍受编号唯一性检查。常规计划在 `excluded` 列出这些专项与平台互斥项及原因，独立报告，不派发、不计入分母、不记通过。Windows 跑 ConPTY，其他平台跑成组粘贴。已入计划的意外跳过仍记阻塞。

无范围参数的 plan 与 `--scope full` 一致，包含 T11 性能和 R11 真实交互。生成计划本身不登录也不连接云盘。真实运行前按[启动与认证](../SKILL.md#启动与认证)处理凭据，计划不能扩大授权。仅获准部分步骤时，把其余步骤标为未运行，说明范围。RQ 单独运行不生成创建、轮询与删除任务。执行顺序以[调度规则](orchestration.md)为准，plan.json 只定义归属。

## 子代理交付

只读取计划中分配给自己的行。每个任务独占 `results/<任务>.json`，主代理也按同一格式提交准备与清理。先写临时文件，完成后原子改名。回执示例节选如下。

```json
{
  "task": "R04",
  "results": [{
    "id": "5.11",
    "status": "PASS",
    "assertions": {"exit": true, "output": true, "requests": true, "state": true},
    "evidence": ["cmd-demo/invocation.json", "evidence/R04/5.11.json"]
  }]
}
```

- `checks` 为必填维度。每项为 true 前逐条检查文档要求。state 包括要求的落点、原件保护、清单和逐文件哈希。matched 必须提供实际命中名称。output、events 等核对相应输出、分流、事件顺序及关键字段。记录预期与实测、耗时、请求数、退出码和脱敏文件证据，不能只写布尔结论。证据为 LOG_DIR 下 evidence 或 cmd-* 的非空文件，禁止记录密钥和签名链接。
- 除指定 TUI 运行器外，使用 `CASE_ID` 匹配计划编号，准备、轮询、核验和清理分别设置 PURPOSE。负向用例登记 EXPECTED_EXIT。真实命令核对同编号所有调用，包括预期失败。用例涉及多次调用时全部留存。先分析日志，再做最终核验。
- 终端的 `tests` 由 `run.mjs --evidence "$LOG_DIR/tui"` 直接产出，不再手写通过记录。若整个驱动无法启动，只对缺少事件的用例交 BLOCKED。平台互斥的 Windows 拖入与其他平台粘贴由运行器区分。其他测试意外跳过按阻塞处理。
- PASS 必须有完整断言，FAIL 附失败证据。BLOCKED、NOT_RUN、MISSING_ASSERTION、MANUAL_REQUIRED、NOT_APPLICABLE 均附 reason。需要人工时只记缺口，不再请求用户操作。仅确实不适用于当前平台或范围的场景可排除，主代理逐条审核。失败计入已执行，阻塞、待人工和缺断言不计通过。

## 核验与补测

```bash
node "$COVER" missing --run-dir "$LOG_DIR"
node "$COVER" verify --run-dir "$LOG_DIR"
```

先查看遗漏，待收尾项不提前重跑。按原负责人补充回执。不得重放不确定写入、覆盖已有终端事件或放弃原始失败证据。若需要对照复测，使用独立的新计划与目录。verify 和 report 均写 coverage.json 与 report.md，逐项列出状态，退出 0 表示适用项全部通过，1 表示仍有缺口或无执行项，2 表示输入或归属错误。

覆盖率以本轮适用场景为分母。报告分开说明 CLI、SDK、终端自动化和真实证据。执行率不等于通过率。脚本检查编号、分派、文件、断言字段、调用退出码和已有的请求预算分析。证据内容、条件默认值、动态组合及尚未登记的场景由独立审计代理复核。不得把自动化子集的通过率当作全部业务场景覆盖率。
