# cloud139

【非官方】中国移动云盘的命令行工具和 Rust 库，支持文件管理、上传下载和单向同步。目前仅支持个人云（`personal_new`）。

[快速开始](#快速开始) · [命令参考](docs/cli.md) · [目录同步](#sync) · [Crate 用法](#以-crate-形式使用)

## 快速开始

### 安装

使用 Rust 1.88 或更高版本，通过 Cargo 安装。包名为 `cloud139-cli`，安装后的命令名为 `cloud139`。

```sh
cargo install cloud139-cli
cloud139 --version
```

也可以从 [GitHub Releases](https://github.com/Cnotech/cloud139/releases) 下载对应平台的压缩包，解压后将可执行文件所在目录加入 `PATH`。从源码构建见[开发命令](docs/commands.md)。

### 登录

1. 登录[移动云盘网页版](https://yun.139.com/)，按 F12 打开开发者工具。
2. 在「应用」→「存储」→「Cookie」中选择 `https://yun.139.com`，复制 `authorization` 的值（不包含 `Basic ` 前缀）。
3. 将下面的 `<TOKEN>` 替换为完整值。

```sh
# 验证凭据并保存配置
cloud139 login -t <TOKEN>

# 查看根目录
cloud139 ls /
```

**请妥善保管 Token 和登录生成的 `cloud139rc.toml`，不要将它们提交到代码仓库。**

## 常用命令

| 操作 | 示例 |
| --- | --- |
| 创建目录 | `cloud139 mkdir -p /backup/photos` |
| 列出目录 | `cloud139 ls /backup` |
| 上传文件 | `cloud139 upload ./photo.jpg /backup/photos` |
| 下载文件 | `cloud139 download /backup/photos/photo.jpg` |
| 复制多个文件 | `cloud139 cp /b.txt /c.txt /backup` |
| 移动文件 | `cloud139 mv /a.txt /backup` |
| 重命名 | `cloud139 rename /backup/a.txt notes.txt` |
| 移到回收站 | `cloud139 rm -y /backup/notes.txt` |
| 从云端同步目录 | `cloud139 sync -r cloud:/backup/photos ./photos` |

单文件上传、目录上传和从本地同步到云端都支持零字节文件。

完整参数和示例见[命令参考](docs/cli.md)，也可运行 `cloud139 <命令> --help`。

## 全局选项

| 参数 | 默认值 | 用途 |
| --- | --- | --- |
| `-c, --config <路径>` | 自动查找 | 只读写指定配置文件 |
| `--format <格式>` | `text` | `json` 输出一份结果，`ndjson` 逐行输出事件 |
| `-v, --verbose <级别>` | `info` | 放在子命令前，如 `cloud139 -v debug ls /` |
| `--log-file <路径>` | 不写文件 | 写入调试日志，文件须不存在且父目录已存在 |

使用 `json` 或 `ndjson` 时，诊断日志写入标准错误，方便脚本读取标准输出。详见[日志与输出](docs/logging.md#标准输出格式)。

## 配置文件

`login` 默认将凭据保存到当前目录的 `cloud139rc.toml`。其他命令优先读取此文件，文件不存在时查找 `~/.config/cloud139/cloud139rc.toml`。指定 `--config` 后，登录和后续命令都应使用同一路径。

CLI 会在凭据临近过期时尝试续期并写回配置。需要调整上传分片大小时，参见[配置字段](docs/cli.md#配置字段)。

## 以 crate 形式使用

需要 Rust 1.88 或更高版本及 Tokio 运行时。在 `Cargo.toml` 中添加依赖。

```toml
[dependencies]
cloud139 = "5"
tokio = { version = "1", features = ["macros", "rt"] }
```

在配置文件所在目录运行以下示例，即可列出个人云根目录的第一页。

```rust,no_run
use cloud139::{Cloud139, Config};
use std::path::Path;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load_from_path(Path::new("cloud139rc.toml"))?;
    let client = Cloud139::new(config)?;
    let cloud = client.personal();
    let result = cloud.list("/").await?;
    for item in result.items {
        println!("{}", item.name);
    }
    Ok(())
}
```

`list` 返回第一页并统计目录总数。浏览大目录时，可用 `list_pages` 按需翻页。更多用法见 [Rust 库说明](packages/lib/README.md)和 [API 文档](https://docs.rs/cloud139/)。
