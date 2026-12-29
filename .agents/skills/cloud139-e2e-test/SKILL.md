---
name: cloud139-e2e-test
description: 维护或执行 cloud139 CLI 端到端回归，核对命令行为、目录映射、文件完整性、结构化输出、请求日志和清理。真实测试只在本轮独立的个人云子树中执行。
---

# cloud139 CLI 端到端回归

夹具、请求日志和脚本测试使用 Node.js 22 或更高版本。先用 `node --version` 检查环境。终端交互套件单独安装原生绑定，普通 CLI 用例使用 Node 内置模块。

- **维护用例**：对照 [CLI 参数](../../../packages/cli/src/cli.rs)、`--help`、服务代码和测试断言，按功能更新当前仓库中受影响的步骤、夹具和预期，移除过时用例。输出格式变更时，对照[标准输出格式](../../../docs/logging.md#标准输出格式)核对 stdout、stderr 和事件断言。用虚构数据核对即可。
- **终端交互**：按[交互模式回归](references/interactive.md)运行正式入口和单独构建的离线服务，核对键鼠、页游标和请求次数。默认使用隔离的回环模拟服务。
- **离线验证**：读[本地测试与故障用例](references/offline.md)。使用临时配置和本地 HTTP mock。根目录误操作、非法参数、恶意名称、符号链接、循环分页和故障注入都在离线测试。按[结构化输出矩阵](references/offline.md#结构化输出)核对命令和断言。
- **真实 E2E**：用户要求真实测试时，先读[准备、并行排程和清理](references/real-run.md)，再按范围选用例。只支持个人云 `personal_new`。写操作限于本轮登记的 UUID 子树和临时目录。使用独立配置，启动时询问用户提供 Token 字符串或扫码后由 Skill 读取登录结果，登录成功后全程自动执行，报告和日志里省略凭据。
- **请求日志**：每轮在仓库根目录的 `logs/` 下新建独立目录，为真实测试的每次 `cloud139` 调用显式指定 `--log-file` 文件名。离线零参数入口保留默认调试日志。整轮日志统一归档，请求量和性能分析只针对被测命令 `PURPOSE=case`，并按功能所需的请求数判断。见[日志收集与分析](references/real-run.md#日志收集与分析)。

| 阶段 | 读取范围 |
| --- | --- |
| 1、12 | [登录、账号容量、隔离、验证和清理](references/real-run.md) |
| 2–5 | [列表、搜索、上传和下载](references/transfers.md) |
| 6–10 | [复制、重命名、移动、建目录和回收](references/mutations.md) |
| 11 | [普通同步、校验和 JSON 报告](references/sync.md) |
| 13 | [离线故障、安全边界、结构化输出和 Rust SDK](references/offline.md) |

真实测试以退出码、路径清单和逐文件 SHA-256 判定。复制、移动和回收命令会等待云端确认全部条目成功。命令结束后仍需独立读取核验实际结果。依赖用例失败时标为阻塞。报告区分本次通过、失败、阻塞、未运行和没有自动化断言的用例。

按[控制台输出规范](../../../docs/development/cli-output.md)和[输出分流用例](references/offline.md#控制台输出分流)分别检查 stdout、stderr 和退出码。结果与预览走 stdout，临时进度、确认和诊断走 stderr。终端样式用伪终端核对，直接重定向会改变布局。真实扫码时只捕获 stdout。命令行为见[命令参考](../../../docs/cli.md)，实现和验证方法见[目录操作与验证](../../../docs/development/directory-operations.md)。保留用例编号以便定位断言和追踪失败。
