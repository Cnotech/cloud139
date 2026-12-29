# cloud139

中国移动云盘的非官方命令行客户端和 Rust Crate。命令行客户端的设计目标是作为官方客户端的替代品，支持交互模式和命令行模式。

![交互演示](docs/assets/interactive.webp)

## 快速开始

### 安装

| 安装方式 | 操作 |
| --- | --- |
| Cargo | 运行 `cargo install cloud139-cli` |
| 预构建二进制 | 从 [GitHub Releases](https://github.com/Cnotech/cloud139/releases) 下载并解压，将可执行文件所在目录加入 `PATH` |
| 本地源码 | 在仓库根目录运行 `cargo install --locked --path packages/cli` |

通过 Cargo 或本地源码安装需要 Rust 1.88 或更高版本。安装后运行 `cloud139 --version` 验证。仅构建可执行文件见[开发命令](https://github.com/Cnotech/cloud139/blob/main/docs/development/commands.md)。

### 交互模式（推荐）

直接运行以下命令进入交互模式。

```sh
cloud139
```

首次启动时，使用中国移动云盘 App 或微信扫码登录，也可以按 `F8` 切换到 [Token 登录](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md#login)。

交互模式支持键盘和鼠标操作，界面底部会显示当前可用的快捷键。按 `?` 查看帮助，按 `q` 退出。

更多用法见[交互模式](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md#interactive)。

### 命令行模式

如果需要执行单次操作或编写自动化脚本，可以使用命令行模式。两种模式共用同一份配置，无需重复登录。

```sh
# Token 登录
cloud139 login -t "YOUR_TOKEN_HERE"

# 列出根目录
cloud139 ls /

# 上传文件
cloud139 upload ./photo.jpg /

# 下载文件到本地，另存为 photo-copy.jpg
cloud139 download /photo.jpg ./photo-copy.jpg
```

详见[命令参考](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md)。

## 配置文件

默认情况下，CLI 优先使用当前目录下的 `cloud139rc.toml`，如果不存在则使用 `~/.config/cloud139/cloud139rc.toml`。可以通过 `-c <路径>` 或 `--config <路径>` 指定自定义配置文件路径。

> 执行非登录命令前，CLI 会检查凭据的有效期并尝试自动续期，如果需要在 CI 或 docker 等场景下使用请考虑给配置文件启用读写权限。

## 以 crate 形式使用

需要 Rust 1.88 或更高版本及 Tokio 运行时。在 `Cargo.toml` 中添加 [`cloud139`](https://crates.io/crates/cloud139) 和 Tokio 依赖。

```toml
[dependencies]
cloud139 = " 6"
tokio = { version = "1", features = ["macros", "rt"] }
```

```rust,no_run
use cloud139::{Cloud139, Config, EntryKind};
use std::path::Path;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load_from_path(Path::new("cloud139rc.toml"))?;
    let client = Cloud139::new(config)?;
    let cloud = client.personal();

    let mut pages = cloud.list_pages("/").await?;
    while let Some(items) = pages.next_page().await? {
        for item in items {
            if item.kind == EntryKind::File {
                println!("{}", item.name);
            }
        }
    }
    Ok(())
}
```
