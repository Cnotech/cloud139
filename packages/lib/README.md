# cloud139

中国移动个人云盘的异步 Rust 客户端，支持个人云 `personal_new`。可列目录、读取缩略图地址、流式读取文件、上传下载、管理目录和执行单向同步。

```toml
[dependencies]
cloud139 = "5"
tokio = { version = "1", features = ["macros", "rt"] }
futures-util = "0.3"
```

使用 [cloud139 CLI](https://github.com/Cnotech/cloud139#快速开始) 登录生成配置。也可以通过 `cloud139::auth::login` 在程序内验证凭据。请妥善保管配置和临时签名地址。

```rust,no_run
use cloud139::{Cloud139, Config, ListOptions, ThumbnailMode};
use futures_util::StreamExt;
use std::path::Path;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load_from_path(Path::new("cloud139rc.toml"))?;
    let client = Cloud139::new(config)?;
    let cloud = client.personal();
    let options = ListOptions::default().with_thumbnails(ThumbnailMode::Standard);
    for item in cloud.list_with_options("/", options).await?.items {
        println!("{} 有缩略图：{}", item.name, item.thumbnails.preferred().is_some());
    }

    let mut file = cloud.open_file("/example.bin").await?;
    while let Some(chunk) = file.next().await {
        println!("收到 {} 字节", chunk?.len());
    }
    Ok(())
}
```

库要求 Rust 1.88 或更高版本。`Cloud139` 可以克隆并跨任务共享连接池。通过 `client.personal()` 获取借用账号的 `PersonalDrive<'_>`，文件和同步操作都从这里调用。通过 `Cloud139::builder(config)` 调整连接和读取超时。配置和选项可从 `Default` 开始设置，匹配可扩展枚举时保留兜底分支。

`list_with_options` 会遍历整个目录计算总数。浏览大目录时可用 `list_pages(path, page_size, thumbnails)` 配合 `next_page()` 按需翻页。调用 `metadata(path)` 或列目录取得文件标识后，同一账号下可通过 `open_file_by_id` 重复打开文件。

`upload_stream` 支持已知大小和 SHA-256 的异步输入，默认每片缓存 8 MiB。秒传可能直接使用摘要对应的内容，请确保摘要可信。常规上传会在发送最后一片前检查长度和摘要。

`ClientError` 提供 `is_timeout()`、`is_transient()`、`is_not_found()`、`http_status()` 和 `api_code()`。收到同步结果后请检查 `SyncOutcome::is_success()`，部分条目失败也可能返回 `Ok`。

按区间读取时使用 `open_file_with_options` 和 `OpenFileOptions::range(2..=5)`。请先检查 `content_range()`，云端可能忽略区间并返回完整文件。

详见 [API 文档](https://docs.rs/cloud139/) 和 [项目说明](https://github.com/Cnotech/cloud139)。采用 MIT 许可证。
