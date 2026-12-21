# cloud139

【非官方】中国移动云盘的命令行工具和 Rust 库，支持文件管理、上传下载和单向同步。目前仅支持个人云（`personal_new`）。

[快速开始](#快速开始) · [命令参考](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md) · [目录同步](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md#sync) · [Rust 库](#以-crate-形式使用) · [API 文档](https://docs.rs/cloud139/)

## 快速开始

### 安装

使用 Rust 1.88 或更高版本，通过 Cargo 安装。包名为 [`cloud139-cli`](https://crates.io/crates/cloud139-cli)，安装后的命令名为 `cloud139`。

```sh
cargo install cloud139-cli
cloud139 --version
```

也可以从 [GitHub Releases](https://github.com/Cnotech/cloud139/releases) 下载对应平台的压缩包，解压后将可执行文件所在目录加入 `PATH`。从源码构建见[开发命令](https://github.com/Cnotech/cloud139/blob/main/docs/commands.md)。

### 登录

1. 登录[移动云盘网页版](https://yun.139.com/)，按 F12 打开开发者工具。
2. 在「应用」→「存储」→「Cookie」中选择 `https://yun.139.com`，复制 `authorization` 的值（不包含 `Basic ` 前缀）。
3. 将下面的 `<TOKEN>` 替换为完整值。

```sh
# 验证凭据并保存配置
cloud139 login -t "<TOKEN>"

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

完整参数和示例见[命令参考](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md)，也可运行 `cloud139 --help` 查看命令列表，或运行 `cloud139 <命令> --help` 查看单个命令的帮助。

## 全局选项

| 参数 | 默认值 | 用途 |
| --- | --- | --- |
| `-c, --config <路径>` | 自动查找 | 只读写指定配置文件 |
| `--format <格式>` | `text` | `json` 输出一份结果，`ndjson` 逐行输出事件 |
| `-v, --verbose <级别>` | `info` | 放在子命令前，如 `cloud139 -v debug ls /` |
| `--log-file <路径>` | 不写文件 | 写入调试日志，文件须不存在且父目录已存在 |

使用 `json` 或 `ndjson` 时，诊断日志写入标准错误，方便脚本读取标准输出。详见[日志与输出](https://github.com/Cnotech/cloud139/blob/main/docs/logging.md#标准输出格式)。

## 配置文件

首次登录时，`cloud139 login` 默认在 `~/.config/cloud139/cloud139rc.toml` 创建配置。无法确定用户目录或新建用户配置失败时，CLI 会打印警告，尝试在当前目录创建 `cloud139rc.toml`。

如果当前目录已有 `cloud139rc.toml`，登录会更新它，其他命令也会优先读取它。当前目录没有配置时，CLI 使用用户目录下的配置。更新已有配置失败时会直接报错。

指定 `--config` 后，CLI 只读写指定路径。例如，运行 `cloud139 login -t "<TOKEN>" -c ./cloud139rc.toml` 可为当前目录创建独立配置。

CLI 会在凭据临近过期时尝试续期并写回配置。需要调整上传分片大小时，参见[配置字段](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md#配置字段)。

## 以 crate 形式使用

需要 Rust 1.88 或更高版本及 Tokio 运行时。在 `Cargo.toml` 中添加 [`cloud139`](https://crates.io/crates/cloud139) 和 Tokio 依赖。

```toml
[dependencies]
cloud139 = "5"
tokio = { version = "1", features = ["macros", "rt"] }
```

使用 `cloud139 login` 生成配置，或通过 `cloud139::auth::login` 在程序中验证凭据。以下示例在配置文件所在目录运行，读取个人云根目录的第一页，查看哪些文件有缩略图。也可以将 `Path::new` 的参数改为登录时输出的配置路径。

```rust,no_run
use cloud139::{Cloud139, Config, ThumbnailMode};
use std::path::Path;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load_from_path(Path::new("cloud139rc.toml"))?;
    let client = Cloud139::new(config)?;
    let cloud = client.personal();
    let mut pages = cloud.list_pages("/", 100, ThumbnailMode::Standard).await?;
    if let Some(items) = pages.next_page().await? {
        for item in items {
            println!("{} 有缩略图：{}", item.name, item.thumbnails.preferred().is_some());
        }
    }
    Ok(())
}
```

`Cloud139` 的克隆共享配置和连接池。使用 `tokio::spawn` 时，将克隆移入任务，再调用 `client.personal()`。请勿记录凭据或临时签名地址。

### 常用接口

| 需求 | 用法 |
| --- | --- |
| 分页浏览 | `list_pages` 按需翻页，`next_page()` 返回 `None` 时结束。需要总数时用 `list` 或 `list_with_options`，它们会读取全部分页，返回第一页和总数。 |
| 查看回收站 | `list_trash()` 请求第一页，默认 100 条。用 `list_trash_with_options` 指定游标和每页条目数，直到 `next_cursor` 为 `None`。 |
| 还原或永久删除 | 将同一账号下选中的 `TrashItem::id` 传给 `restore_from_trash` 或 `purge_from_trash`，每批 1 到 100 个不同标识。成功表示服务端已受理。 |
| 重复读取文件 | 用 `metadata` 或列表取得 `item.id`，在同一账号下调用 `open_file_by_id`。 |
| 流式下载 | `open_file` 打开完整文件。`open_file_with_options` 可请求字节区间，需检查 `content_range()`，云端可能返回完整文件。 |
| 流式上传 | `upload_stream` 需要已知长度和可信的 SHA-256。服务端确认秒传时可能不读取输入。 |
| 单向同步 | 用 `plan_sync` 预览，调用 `execute()` 执行。即使返回 `Ok`，也需用 `SyncOutcome::is_success()` 检查是否有条目失败。 |
| 凭据续期 | `auth::refresh_token_if_due` 返回新配置后，由调用方保存并用它创建新客户端。 |

回收站可能有同名条目，还原位置由服务端决定。**永久删除无法撤销，目录及其内容将一并删除。** 提交永久删除前，库会分页核对全部标识，若有条目不在回收站内则整批不提交。核对期间请避免其他客户端同时还原这些条目。

### 从 4.x 升级

- 文件和同步操作迁至 `client.personal()`。用 `ListOptions::with_thumbnails` 代替配置字段 `use_large_thumbnail`。
- `FileItem::size` 和 `modified` 分别为 `Option<u64>` 和 `Option<chrono::DateTime<chrono::Utc>>`。
- 配置和选项从 `Default` 开始设置。匹配标有 `#[non_exhaustive]` 的枚举时保留兜底分支，解构可扩展字段时使用 `..`。
- 同步操作通知改用 `SyncOptions::with_action_callback`。错误判断可用 `ClientError` 的 `is_timeout()`、`is_not_found()`、`is_transient()`、`http_status()` 和 `api_code()`。
