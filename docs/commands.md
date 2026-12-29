# 从源码构建安装

在仓库根目录执行以下命令。需要 Rust 1.88 或更高版本和 Cargo。

```sh
# 从本地源码编译并安装命令行工具
cargo install --locked --path packages/cli

# 检查安装结果
cloud139 --version
```

如果终端找不到 `cloud139`，请将 Cargo 的安装目录加入 `PATH`。默认目录在 Linux 和 macOS 上是 `~/.cargo/bin`，在 Windows 上是 `%USERPROFILE%\.cargo\bin`。

如果只想生成可执行文件，可在仓库根目录运行 `cargo build --release --locked`。默认输出位置为 `target/release/cloud139`，Windows 下为 `target/release/cloud139.exe`。

安装后可按[快速开始](../README.md#快速开始)登录，再查阅[命令参考](cli.md)。测试和发布流程见[开发命令](development/commands.md)。
