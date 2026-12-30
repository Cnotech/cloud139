# 离线回归和故障用例

使用虚构凭据、临时配置和只监听回环地址的 mock。运行前审查所选测试的请求目标。需要网络获取依赖时单独处理，缓存就绪后给 Cargo 加 `--locked --offline`。此选项只控制 Cargo 下载，测试的网络访问需另行隔离。若使用代理限制外连，在测试进程中将 HTTP、HTTPS 和 ALL_PROXY 指向不可用的回环端口，只让 localhost、127.0.0.1、::1 直连。

缓存就绪后，用 `cargo test --workspace --locked --offline` 跑全量 Rust 回归，包含等待真实 90 秒空闲超时的本地 mock 用例。另运行下方的 Node.js 脚本测试和 13.23 的终端检查。定向回归可把用例表中的测试名作为 Cargo 过滤条件。仅报告实际运行并命中相关断言的用例。

由代理执行离线 CLI 用例时，通过[统一日志运行器](logging.md#日志收集与分析)采集日志。运行器始终传入独立的 `--config`。需要省略该参数的用例 1.4 和 clean 恢复用例由 Cargo 或离线终端测试直接启动 CLI 子进程，测试夹具负责隔离配置和输出。

## 任务索引

按任务读取具体矩阵。全量时 O00 统一运行 Rust 工作区和脚本测试，留存命中测试名、退出码与失败。O00 在[终端构建](interactive.md#分组)就绪后运行 fixture、cli-output 和 real-entry 三组 Node 测试。O03、O07 复用 cli-output 的逐项结果，定向执行时由首个需要的任务运行一次。real-entry 只核验模拟环境下 R11 导航与预览，不计入真实回执。各任务复用记录，补齐独立 CLI、伪终端、release 或故障断言。下面的定向命令只按需运行，避免重复等待 13.22。零命中、只有实现描述或内部单测时不能认定对应 E2E 已通过。

- O01 [参数与业务错误](offline/arguments.md)
- O02 [认证与容量](offline/authentication.md)
- O03 [结构化输出与搜索](offline/output.md)
- O04 [路径与分页](offline/filesystem.md)
- O05 [传输、故障与日志](offline/faults.md)
- O06 [同步与清理](offline/sync.md)
- O07 [终端输出与传输进度](offline/progress.md)
- O08 [SDK 专项](offline/sdk.md)
- OSH [分享管理](share.md)
- O09 [本地恢复](offline/clean.md)

```bash
cargo test --locked --offline -p cloud139-cli --test clean_test
cargo test --locked --offline -p cloud139-interactive --lib paths::clean
node .agents/skills/cloud139-e2e-test/scripts/tui/run.mjs clean
cargo test --locked --offline -p cloud139-cli --test commands_test
cargo test --locked --offline --workspace search
cargo test --locked --offline -p cloud139-cli --test directory_operations_test
cargo test --locked --offline -p cloud139-cli --test storage_support_test
cargo test --locked --offline -p cloud139-cli --test directory_operations_test boundaries::
cargo test --locked --offline -p cloud139-cli --test directory_operations_test ndjson_sync_limits
cargo test --locked --offline -p cloud139 --lib services::upload::transfer::tests
node --test .agents/skills/cloud139-e2e-test/scripts/*.test.mjs
node --test .agents/skills/cloud139-e2e-test/scripts/tui/{fixture,cli-output,real-entry}.test.mjs
cargo test --locked --offline -p cloud139-cli --test sync_retry_test
cargo test --locked --offline -p cloud139-cli --test log_file_test
cargo test --locked --offline -p cloud139 --lib api_path_paging_test
cargo test --locked --offline -p cloud139 --lib pagination_cursor_guard_test
cargo test --locked --offline -p cloud139 --lib download_dir_paging_test
cargo test --locked --offline -p cloud139 --test open_file_test
cargo test --locked --offline -p cloud139 --lib personal_pc_test
cargo test --locked --offline -p cloud139 --test sync_executor_test
cargo test --locked --offline -p cloud139 --lib stability::
cargo test --locked --offline -p cloud139-cli --test directory_operations_test sync_stability
```

## 终端交互

使用[交互模式回归](interactive.md)中的 `offline-tui` 专用构建和回环模拟服务执行 A01–A15。执行前确认状态目录、配置和日志均属于本轮夹具。
