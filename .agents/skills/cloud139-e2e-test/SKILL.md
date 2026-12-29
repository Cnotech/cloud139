---
name: cloud139-e2e-test
description: 维护或并行执行当前仓库 cloud139 的 CLI、交互终端和真实个人云端到端回归，检查场景覆盖、请求日志与清理。仅明确要求真实测试时访问个人云。
---

# cloud139 端到端回归

## 先确定范围

- 真实测试一开始，主代理询问「本次测试如何提供 Token？」让用户选择「提供 Token 字符串」或「扫码登录，由 Skill 读取登录结果」。本轮已选则沿用。按[真实准备与清理](references/real-run.md)登录一次，成功后所有测试、确认、核验和清理由代理自动完成，不再要求用户参与。
- 仅维护、审计或离线验证不询问凭据、不访问生产端点。默认用临时配置和回环 mock。所有脚本要求 Node.js 22+。
- 维护时对照 [CLI 定义](../../../packages/cli/src/cli.rs)、`--help`、服务实现、[输出格式](../../../docs/logging.md#标准输出格式)和实际断言。按受影响的任务更新用例、脚本和索引，保留有效编号，移除过时内容。未经用户明确要求不要修改 README.md。

## 执行

1. 主代理读[调度规则](references/orchestration.md)，按[覆盖检查](references/coverage.md)生成本轮计划。多任务默认显式创建多个独立上下文的 Sub Agent 并行执行，空闲即补位。单个任务直接执行。子代理只读[执行约定](references/worker.md)、对应环境规则和分配的任务文档，不再派生代理。
2. 主代理统一准备构建和夹具。按下表选取任务，不把全部矩阵装入每个上下文。
3. 对照计划逐例审核结果与[请求证据](references/logging.md)。补测遗漏，停止本轮服务并核验在途操作。主代理统一执行清理与报告，失败也要收尾。

| 范围 | 任务与入口 |
| --- | --- |
| O00–O09 | [离线 CLI、故障、SDK 和脚本](references/offline.md) |
| T01–T12 | [交互 A01–A15、性能、clean](references/interactive.md) |
| R01、R12 | [登录、配置隔离与收尾](references/real-run.md) |
| R02–R10、容量与真实交互 | [云端任务表](references/orchestration.md#真实任务) |

## 不可省略的检查

仅使用 `personal_new`。写入仅限登记的 UUID 子树和本轮临时目录，提交一次，按[核验规则](references/real/verify.md)独立检查真实落点和逐文件 SHA-256。禁止在日志、上下文交接和报告中暴露凭据、二维码或签名链接。

目标是覆盖所有可端到端验证的场景。单测、界面提示或退出码不能单独证明整条链路通过。核对[控制台分流](references/offline/progress.md#控制台输出分流)，按命令、平台和环境列出通过、失败、阻塞、未运行与缺少断言的场景。
