# 开发命令

在工作区根目录执行。

```sh
cargo build --locked
cargo build --release --locked
cargo check --workspace --all-targets --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked --no-fail-fast
```

`cargo build` 默认构建 CLI 及其依赖的库，加 `--release` 构建发布版本，可执行文件位于 `target/release/`。CI 在 Linux、macOS 和 Windows 的 stable 工具链上运行 Clippy 与工作区测试。Linux 还运行 `bash scripts/check-rust-file-length.sh`，对超过 500 行的 Rust 源文件发出告警，跳过各包的 `src/tests/`。见 [CI 工作流](../../.github/workflows/ut.yml)。

如果 Release 或 Unit Tests 首次运行失败，[macOS 自动重试工作流](../../.github/workflows/retry-macos.yml)会检查被取消的 `macos-latest` 任务。只有未分配运行器、未执行任何步骤，且 GitHub 注解确认因容量不足无法接单时，才会单独重跑该任务。每次符合条件的失败后依次等待 3、10、30 分钟，最多重试 3 次。等待期间手动重跑会停止自动重试。编译失败、测试失败和手动取消不会触发重试。

## 定向验证

修改 CLI 启动顺序、配置位置或格式、任务库或实例锁后，核对 [clean 独立启动约束](../specs/clean.md) 并在隔离环境运行[恢复回归](../../.agents/skills/cloud139-e2e-test/references/offline.md#本地故障恢复)。不要用真实用户目录验证删除。

```sh
cargo test --locked -p cloud139-cli --test clean_test
cargo test --locked -p cloud139-interactive --lib paths::clean
node --test --test-name-pattern='CLEAN[.]' .agents/skills/cloud139-e2e-test/scripts/tui/offline.test.mjs
```

```sh
# 检查命令帮助
cargo run --locked -- sync --help

# 运行 CLI 参数测试
cargo test --locked -p cloud139-cli --bin cloud139 commands_args_test

# 运行库的分页协议测试
cargo test --locked -p cloud139 --lib api_path_paging_test
```

HTTP mock 测试需要监听本地回环端口。依赖已缓存时，可以给 Cargo 加 `--offline`，它限制 Cargo 获取依赖，测试代码的网络访问仍由运行环境控制。真实云盘回归按 [cloud139-e2e-test 技能](../../.agents/skills/cloud139-e2e-test/SKILL.md)执行。

## 发布版本

推送到 `main` 时，如果远端已有任意 Git 标签指向本次推送的提交，Unit Tests 工作流只检查标签，跳过后续任务。手动发布时可用 `git push --atomic origin HEAD refs/tags/vX.Y.Z` 同时推送当前分支和本次标签，避免分支先到达而重复运行测试。PR 仍照常检查。

[持续集成](../../.github/workflows/ut.yml) 会用 Rust 1.88 分别检查个人云库、交互库和 CLI，在稳定版检查公开文档、默认特性、打包后的下游项目和 CLI 安装。已有当前主版本的稳定版标签时，通过 [cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks-action) 与该主版本的最新稳定版比较。

使用 [bump-version 技能](../../.agents/skills/bump-version/SKILL.md) 升级版本时，AI 会在本地对比升级前的版本标签与当前提交，把中文摘要和完整变更链接写入版本提交正文。手动发布时也可以沿用此格式。提交标题须为 `chore: bump version to vX.Y.Z`，版本号与标签一致，正文以 `## 更新内容` 开头，包含至少一条以 `- ` 开头的要点。整个正文都会公开显示。未匹配此格式时，工作流使用 GitHub 自动生成的发布说明。

推送与工作区版本一致的标签（如 `v5.0.0`）会触发 [Release](../../.github/workflows/release.yml)。版本校验、测试和发布演练在 `verify` 中执行，同时 `build` 矩阵并行构建 Windows、macOS、Linux musl 和 Linux GNU 四个版本的 CLI。

验证和四项构建全部通过后，工作流并行发布 GitHub Release 和 crates.io 包。GitHub Release 附带四个 CLI 压缩包。crates.io 先发布库 `cloud139`，等库进入索引后再发布命令行工具 `cloud139-cli`。如果只有部分发布任务失败，只重跑失败的任务，避免重复发布已上传的包。

1. 首次发布前，在 [crates.io](https://crates.io/settings/profile) 验证邮箱，在 [API tokens](https://crates.io/settings/tokens) 创建允许发布两个新 crate 的短期令牌。请勿将令牌写入仓库或日志。
2. 在 [GitHub Environments](https://github.com/Cnotech/cloud139/settings/environments) 创建 `crates-io` 环境，限制到发布标签 `v*`，将令牌保存为环境密钥 `CARGO_REGISTRY_TOKEN`。
3. 提交并推送代码，确认主分支检查通过，再创建并推送对应版本标签。
4. 首次发布成功后，建议为 `cloud139` 和 `cloud139-cli` 分别启用 [Trusted Publishing](https://crates.io/docs/trusted-publishing)。两处都填写仓库 `Cnotech/cloud139`、工作流文件名 `release.yml`、环境 `crates-io`，然后删除环境密钥并撤销首次使用的令牌。没有该密钥时，工作流自动使用 GitHub OIDC 换取短期凭据。

本地发布演练使用 Cargo 1.90 或更高版本。第一步检查发布元数据。第二步独立打包库和 CLI，用新生成的归档编译下游项目、试装 CLI 并检查命令名和版本。

```sh
cargo publish --dry-run --locked --no-verify -p cloud139 -p cloud139-cli --registry crates-io
bash scripts/check-crate-consumer.sh
```
