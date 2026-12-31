# cloud139 开发指南

## 提交规范

- 每完成一个改动，必须立即执行 `git commit`，仅提交与该改动相关的内容。
- 提交信息必须符合[约定式提交（Conventional Commits）1.0.0](https://www.conventionalcommits.org/zh-hans/v1.0.0/) 规范。

## 版本兼容性

- 默认不为历史版本保留额外的兼容代码。内部实现可直接重构，删除私有的废弃接口、冗余别名和过渡逻辑。
- 公开 API 和 CLI 遵循 SemVer。同一主版本内保持兼容，包括 CLI 参数、默认行为、结构化输出和退出码。破坏性变更通过新的主版本发布，并说明影响和迁移方式。
- 单独评估升级对配置、任务记录、同步规则和基线等持久化数据的影响。无法安全读取时保留原数据，明确提示恢复方式及其影响。
- 客户端与服务端按协议版本判断兼容性。协议不兼容时拒绝连接并提示升级。
- 确需额外维护历史版本兼容逻辑时，先向用户说明收益和维护成本，获得用户明确同意后再实施。

## 文档位置

- `docs/` 根目录存放[命令参考](docs/cli.md)和用户指南。开发规范、协议实现及验证方法放在 [`docs/development/`](docs/development/)，需求、设计和验收记录放在 [`docs/specs/`](docs/specs/)。

## 代码边界

- 开发交互模式时遵循[交互模式的弹窗与提交规范](docs/development/interactive.md)，为每个弹窗按钮[绑定并展示快捷键](docs/development/interactive.md#弹窗按钮与快捷键)，按操作决定是否确认，保持异步等待期间的弹窗连续，核对取消、失败恢复和完成刷新。
- [底部快捷键提示](docs/development/interactive.md#底部快捷键提示)只展示当前场景的常用操作。未经用户明确授权，不得新增非常用操作的底部提示，包括宽屏、特定状态和弹窗底部。新增功能或绑定快捷键不代表获准在底部展示。
- 复用[公共交互组件](docs/development/interactive.md#视觉与布局)和[弹窗状态提示行](docs/development/interactive.md#弹窗状态提示)。等待、提交、失败、重试和弹窗内回执共用操作栏分隔线正上方的一行，禁止在按钮区、滚动正文或主界面重复显示。
- 所有平台的交互模式预览和确认弹窗都禁止用 Space 或双击跳过、恢复普通条目，不显示「Space 跳过 / 恢复」。仅当当前页存在可切换处理方式的冲突项时，清单才显示「Space 切换冲突处理」，且只对这些冲突项生效。移入回收站、还原和永久删除的范围只能在原列表调整。见[弹窗按钮与快捷键](docs/development/interactive.md#弹窗按钮与快捷键)。
- 按[操作反馈位置](docs/development/interactive.md#操作反馈位置)展示一次回执。菜单操作成功且无需后续交互时，关闭菜单，在主界面左下角显示 Toast。失败需重试时保留菜单并在菜单内提示。详情弹窗内的辅助操作保留详情，反馈留在弹窗内。
- `packages/cli`（`cloud139-cli`）负责参数、输出及退出码。每个子命令在 `commands/` 下保留独立适配器，别名复用同一适配器。`packages/interactive`（`cloud139-interactive`）负责终端客户端、后台服务、任务队列和单向同步调度。库 `packages/lib`（`cloud139`）负责认证、协议和文件操作，通过 `ConfigStore` 管理配置选择、原子保存和凭据续期写回。见[项目结构](docs/development/structure.md)。
- 每个子命令适配器返回独立的结果结构体，在 `presentation/output/` 的同名模块中实现 `Present`。命令内部的多种结果状态可用私有枚举表示。所有结果和预览由 `commands/mod.rs` 统一调用 `result.present(console, transfers)` 输出，适配器不直接打印或调用展示函数。登录和删除确认等交互由 `presentation/prompt/` 处理，实时传输进度由 `presentation/progress/` 显示。
- 库的认证、文件操作和同步公开接口使用 `Result<T, ClientError>`，常规配置读写使用 `Result<T, ConfigError>`。`anyhow::Result` 可用于库内部和 CLI，转换成公开错误时保留原始错误链。`--force`、`--recursive` 等命令行提示由 CLI 生成。
- CLI 和库的操作入口仅支持个人云 `personal_new`。入口校验配置，内部复用已校验的配置；需要前置校验的命令在凭据续期和远端操作前检查参数。
- 目录模块使用 `<模块名>/mod.rs`，实现按职责放在对应文件。调用方优先从定义模块导入。见[代码约定](docs/development/style.md)。
- 交互模式和 CLI 遵循[终端计数展示](docs/development/style.md#终端计数展示)，只列非零分类，全部为空时说明实际状态，保留有业务意义的零值。
- 终端展示本地路径时，字符串使用 `cloud139::display_path`，本机 `Path` 使用 `cloud139::display_native_path`。普通 Windows 盘符路径如 `\\?\C:\资料` 显示为 `C:\资料`，UNC 网络共享、设备、卷和其他特殊路径保留原样。先格式化路径再拼接文案、计算宽度。文件操作、路径比较、协议、持久化及 JSON/NDJSON 路径字段始终使用原值。
- 自有代码注释和日志正文使用简体中文。使用各包的日志宏，调试字段使用稳定的英文 `key=value`。Token、Cookie 和其他凭据不得出现在日志中。见[日志约定](docs/development/logging.md)。

## 验证

- 公开 API 或 CLI 行为测试放在对应包的 `tests/`，需要访问 crate 内部接口的独立测试放在 `src/tests/`。私有实现的单测可在对应源码文件中用 `#[cfg(test)]` 内联。
- 在业务模块中单独定义的测试辅助函数使用 `#[cfg(test)]` 和 `_for_test` 后缀。测试模块中的用例和夹具按职责命名。
- 常用检查为 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked` 和 `cargo test --workspace --locked`。构建和定向测试见[开发命令](docs/development/commands.md)。
- CLI 命令或影响 CLI 的库行为变更后，立即核对 [cloud139-e2e-test 的 SKILL.md](.agents/skills/cloud139-e2e-test/SKILL.md) 及相关参考文档（`README.md` 除外）和脚本。技能只覆盖当前仓库中的 cloud139，无需向下兼容。按功能直接更新对应的命令示例、测试矩阵和预期结果，覆盖当前参数、默认值及行为。删除过时内容，不按版本追加变更说明或兼容性用例。
- 用户要求在真实云盘测试时，使用 [cloud139-e2e-test 技能](.agents/skills/cloud139-e2e-test/SKILL.md)。

除非用户明确要求，否则不得修改 [README.md](README.md)。按要求更新其中的命令参数、默认值或行为说明时，须对照 `--help` 和相关测试，并遵循[命令文档约定](docs/development/command-docs-style.md)。
