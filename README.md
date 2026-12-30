# cloud139

中国移动云盘的非官方命令行客户端和 Rust Crate。命令行客户端的设计目标是作为官方客户端的替代品，支持交互模式和命令行模式。

![交互演示](https://raw.githubusercontent.com/Cnotech/cloud139/main/docs/assets/interactive.webp)

## 安装

### 通过 Cargo 安装

```sh
cargo install cloud139-cli
cloud139 --version
```

### 通过预构建二进制安装

从 [GitHub Releases](https://github.com/Cnotech/cloud139/releases) 下载对应平台的压缩包，解压后将可执行文件所在目录加入 `PATH`。

### 从源码构建

在仓库根目录运行以下命令：

```sh
cargo build -r
```

## 快速开始

### 【推荐】运行交互模式

运行以下命令进入交互模式，支持键盘和鼠标操作：

```sh
cloud139
```

支持服务端与客户端分离运行，详见[交互模式](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md#interactive)。

### 使用命令行模式

如果需要执行单次操作或编写自动化脚本，可以使用命令行模式：

```sh
# 扫码或 Token 登录
cloud139 login qrcode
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

交互模式与命令行模式的配置文件读写策略是一致的。默认情况下，CLI 优先使用当前目录下的 `cloud139rc.toml`，如果不存在则使用 `~/.config/cloud139/cloud139rc.toml`。支持通过 `-c <路径>` 或 `--config <路径>` 指定自定义配置文件路径。

> CLI 会自动检查凭据的有效期并尝试自动续期，如果需要在 docker 等场景下使用请考虑给配置文件启用读写权限。

## 以 crate 形式使用

需要 Rust 1.88 或更高版本及 Tokio 运行时。在 `Cargo.toml` 中添加 [`cloud139`](https://crates.io/crates/cloud139) 和 Tokio 依赖。

```toml
[dependencies]
cloud139 = "7"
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
