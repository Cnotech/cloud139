# cloud139

中国移动个人云盘的异步 Rust 客户端，支持文件管理、流式传输和单向同步。需要 Rust 1.88 或更高版本及 Tokio 运行时。

[API 文档](https://docs.rs/cloud139/) · [命令行工具](https://github.com/Cnotech/cloud139#快速开始)

## 快速开始

```toml
[dependencies]
cloud139 = "5"
tokio = { version = "1", features = ["macros", "rt"] }
```

使用 `cloud139 login` 生成 `cloud139rc.toml`，或通过 `cloud139::auth::login` 在程序中验证凭据。下面的示例按需读取根目录的第一页，查看哪些文件有缩略图。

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

## 常用接口

| 需求 | 用法 |
| --- | --- |
| 分页浏览 | `list_pages` 按需翻页，`next_page()` 返回 `None` 时结束。需要总数时用 `list` 或 `list_with_options`，它们会读取全部分页。 |
| 重复读取文件 | 用 `metadata` 或列表取得 `item.id`，在同一账号下调用 `open_file_by_id`。 |
| 流式下载 | `open_file` 打开完整文件。`open_file_with_options` 可请求字节区间，需检查 `content_range()`，云端可能返回完整文件。 |
| 流式上传 | `upload_stream` 需要已知长度和可信的 SHA-256。服务端确认秒传时可能不读取输入。 |
| 单向同步 | 用 `plan_sync` 预览，调用 `execute()` 执行。即使返回 `Ok`，也需用 `SyncOutcome::is_success()` 检查是否有条目失败。 |
| 凭据续期 | `auth::refresh_token_if_due` 返回新配置后，由调用方保存并用它创建新客户端。 |

## 从 4.x 升级

- 文件和同步操作迁至 `client.personal()`。用 `ListOptions::with_thumbnails` 代替配置字段 `use_large_thumbnail`。
- `FileItem::size` 和 `modified` 分别为 `Option<u64>` 和 `Option<chrono::DateTime<chrono::Utc>>`。
- 配置和选项从 `Default` 开始设置。匹配标有 `#[non_exhaustive]` 的枚举时保留兜底分支，解构可扩展字段时使用 `..`。
- 同步操作通知改用 `SyncOptions::with_action_callback`。错误判断可用 `ClientError` 的 `is_timeout()`、`is_not_found()`、`is_transient()`、`http_status()` 和 `api_code()`。
