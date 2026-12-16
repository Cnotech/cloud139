# cloud139

139 云盘（移动云盘）的命令行客户端和 [Rust 库](#以-crate-形式使用)，支持文件管理、上传下载和目录同步。

> 当前仅支持个人云。家庭云、和家亲、群组盘及其他存储类型会统一返回“未实现：当前仅支持个人云”。

## 功能特性

- 账号登录
- 文件列表查看
- 文件上传/下载
- 文件删除
- 目录创建
- 文件移动
- 文件复制
- 文件重命名
- 目录同步

## 快速开始

### 安装

从 [GitHub Releases](https://github.com/Cnotech/cloud139/releases) 下载对应平台的预编译二进制文件，然后添加到系统 PATH 中。

或者从源码编译：

```bash
# 克隆项目
git clone https://github.com/Cnotech/cloud139.git
cd cloud139

# 编译
cargo build --locked --release

# 可执行文件位于 target/release/cloud139，Windows 下为 cloud139.exe
```

### 登录

```bash
cloud139 login -t <YOUR_TOKEN>
```

Token 需要使用浏览器登陆移动云盘后打开开发者工具获取，具体步骤如下：
- 打开浏览器，登录[移动云盘网页版](https://yun.139.com/)
- 打开开发者工具（F12 或右键点击 -> 检查）
- 切换到`应用（Application）`标签页，点击`存储（Storage）`-`Cookie`-`https://yun.139.com`
- 找到 `authorization` 项，复制其值。值以 `Basic ` 开头时，用引号包住完整值，例如 `cloud139 login -t "Basic <TOKEN>"`

> 更多详情可参考：[AList 文档](https://alistgo.com/zh/guide/drivers/139.html#%E6%96%B0%E4%B8%AA%E4%BA%BA%E4%BA%91)

### 基本使用

登录校验通过后保存配置。

```bash
# 列出根目录文件
cloud139 ls /

# 列出指定目录文件
cloud139 ls /myfolder

# 上传文件到根目录
cloud139 upload ./file.txt /

# 上传文件到指定目录
cloud139 upload ./photo.jpg /backup/

# 下载文件到当前目录
cloud139 download /file.txt

# 下载文件到指定路径
cloud139 download /file.txt ./downloads/myfile.txt

# 删除文件
cloud139 rm /file.txt -y

# 移动单个文件
cloud139 mv /old.txt /existing-directory/

# 移动多个文件到目录
cloud139 mv /file1.txt /file2.txt /folder/

# 复制单个文件到指定目录
cloud139 cp /file.txt /backup/

# 复制多个文件到目录
cloud139 cp /file1.txt /file2.txt /backup/

# 重命名文件
cloud139 rename /oldname.txt newname.txt
```

目录也可以直接上传、下载、复制、移动和删除。上传路径末尾的 `/` 决定是否包含源目录名，下载时则根据目标路径决定写入位置。

```bash
# 上传到 /backup/photos，自动创建缺失的目录
cloud139 upload ./photos /backup

# 将 photos 的内容直接上传到 /backup
cloud139 upload ./photos/ /backup

# 将目录内容下载到尚不存在的 ./photos
cloud139 download -r /backup/photos ./photos

# 下载到 ./downloads/photos，保留源目录名
cloud139 download -r /backup/photos ./downloads/

# 递归列出目录并遍历全部分页
cloud139 ls -R /backup

# 将各目录的列表保存为 JSON
cloud139 ls -R /backup -o tree.json

# 创建目录及缺失的父目录
cloud139 mkdir -p /a/b/empty

# 复制目录到已有目录
cloud139 cp /backup/photos /existing-destination/

# 移动目录到已有目录
cloud139 mv /backup/photos /existing-destination/

# 将目录及其内容移到回收站
cloud139 rm -r --yes /a

# 将本地目录递归同步到云端
cloud139 sync ./local/path cloud:/remote/path -r

# 将云端目录递归同步到本地
cloud139 sync cloud:/remote/path ./local/path -r
```

目录上传会逐个处理文件，包括与云端同名且同大小的文件。已有同名文件默认报错。`--force` 允许云端为新文件分配名称。

`ls -R` 忽略页码和每页数量设置，读取每个目录的全部分页。使用 `-o` 时，JSON 文件包含目录对象数组（包括空目录），每个对象含 `path`、`total` 和 `items`。循环游标或重复目录 ID 会报错。

递归任务失败时，此前成功的条目会保留。路径检查、同名冲突和部分失败的处理见 [目录操作与验证](docs/directory-operations.md)。

## 全局选项

| 参数 | 简写 | 默认值 | 说明 |
|------|------|--------|------|
| --format | - | text | 标准输出格式，可选 text、json、ndjson，可放在子命令前后 |
| --verbose | -v | info | 在子命令前使用 `-v debug` 开启调试日志 |
| --config | -c | - | 仅使用指定的配置文件。`login` 将配置写入该路径 |
| --log-file | - | - | 新建文件并写入调试日志，可放在子命令前后 |

`--log-file` 需要指定一个尚不存在的文件，父目录须已存在。日志路径应与配置、命令输出及本地传输目录分开。文件记录调试日志，`-v` 控制终端日志级别。`sync --format json` 在 stdout 输出一行 JSON。

```bash
# 记录同步扫描与执行阶段的 API 请求
cloud139 sync ./source cloud:/backup --verify --format json --log-file /tmp/cloud139-verify.log
```

`--format json` 输出一份命令结果。`--format ndjson` 按行输出命令事件，适合读取传输中的字节数和平均速度。两种格式的诊断日志均写到标准错误。

```bash
cloud139 ls /backup --format json
cloud139 upload ./app.7z /backup --format ndjson
cloud139 sync ./source cloud:/backup -n --format ndjson
```

事件结构和日志字段见 [日志与输出](docs/logging.md)。

## 命令参考

### login

登录139云盘账号。

```bash
cloud139 login -t <TOKEN>
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| --token | -t | 是 | 从浏览器开发者工具获取的 Base64 Token，可带 `Basic ` 前缀 |

**示例：**

```bash
# 登录
cloud139 login -t your_authorization_token
```

### ls

列出云盘文件。修改时间按 UTC 显示到秒，缺失时为空，大小未知时显示为 0。CLI 不请求或输出缩略图地址。

```bash
cloud139 ls [-R] [-p <页码>] [-s <数量>] [-o <输出文件>] [路径]
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 路径 | - | 否 | 远程目录路径，默认 `/` |
| --page | -p | 否 | 页码，默认：1 |
| --page-size | -s | 否 | 每页数量，默认：100 |
| --recursive | -R | 否 | 递归列出全部目录和分页 |
| --output | -o | 否 | 将结果输出为JSON到指定文件 |

**示例：**

```bash
# 列出根目录
cloud139 ls

# 列出指定目录
cloud139 ls /myfolder

# 分页查看，每页50条，查看第2页
cloud139 ls / -p 2 -s 50

# 将结果输出为JSON文件
cloud139 ls / -o result.json
```

### upload

上传文件或递归上传本地目录到云盘。目录上传保留空目录，并创建缺失的云端目标目录。单文件上传要求目标目录已存在。

目录上传复用已解析的父目录 ID 和同名检查结果，并记录云端为本次上传分配的文件名。创建目录后会确认实际名称。文件写入失败后，下次处理同一父目录时会重新读取条目。

单个文件的上传大小上限因账号而异。超过上限时，报错会显示文件大小和云盘返回的错误码。

分片上传有 90 秒无进展超时，而非 90 秒总时限。超时会报告分片编号，并区分请求体尚未全部交给 HTTP 客户端（`phase=sending_body`）与全部交给客户端但尚未收到响应（`phase=awaiting_response`）。交给客户端不代表云端已确认。

上传目录时，单个文件失败后仍会处理其余文件，最后汇总成功和失败数量。有文件上传失败时，退出码为 1。创建目录失败会停止上传。

```bash
cloud139 upload <本地路径> [远程目录] [-f]
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 本地路径 | - | 是 | 本地文件或目录；末尾 / 表示仅上传目录内容 |
| 远程目录 | - | 否 | 云盘目标目录，默认：/ |
| --force | -f | 否 | 允许上传同名文件，由云端为新文件分配名称。文件与目录同名时会报错 |

**示例：**

```bash
# 上传文件到根目录
cloud139 upload ./file.txt /

# 上传文件到指定目录
cloud139 upload ./folder/photo.jpg /backup/

# 上传同名文件，由云端为新文件分配名称
cloud139 upload ./file.txt / -f
```

### download

从云盘下载文件，使用 `-r / --recursive` 递归下载目录并保留空目录。不带 `-r` 下载目录会报错。

```bash
cloud139 download [-r] <远程路径> [本地路径]
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 远程路径 | - | 是 | 云盘文件或目录路径 |
| --recursive | -r | 否 | 递归下载目录 |
| 本地路径 | - | 否 | 默认保存到当前目录下的同名文件或目录。下载云端根目录默认使用 `./download` |

**示例：**

```bash
# 下载文件到当前目录
cloud139 download /file.txt

# 下载文件到指定路径
cloud139 download /folder/photo.jpg ./downloads/
```

### rm

将云盘文件或目录移到回收站。

```bash
cloud139 rm [-r] --yes <路径>
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 路径 | - | 是 | 要删除的文件或目录路径 |
| --yes | -y | 是 | 确认删除 |
| --recursive | -r | 目录必需 | 确认递归删除目录 |

**示例：**

```bash
# 删除文件
cloud139 rm /file.txt -y

# 删除目录
cloud139 rm -r --yes /folder
```

### mkdir

在云盘创建目录。

```bash
cloud139 mkdir [-p] <路径>
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 路径 | - | 是 | 新目录路径，格式：/父目录/新目录名 |
| --parents | -p | 否 | 递归创建父目录；已有目录成功，同名文件报错 |

**示例：**

```bash
# 创建目录
cloud139 mkdir /newfolder

# 递归创建嵌套目录；重复执行成功
cloud139 mkdir -p /parent/child
```

### mv

移动文件或目录。一次移动多个条目时，共用预检期间已读取的目录分页。

```bash
cloud139 mv <源路径...> <目标路径> [-f]
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 源路径 | - | 是 | 源文件或目录路径；个人盘支持多个，用空格分隔 |
| 目标路径 | - | 是 | 必须是已有目录，不能是文件或缺失路径 |
| --force | -f | 否 | 目标目录已有同名文件时，仍提交移动。涉及目录的同名冲突会报错 |

**示例：**

```bash
# 移动单个文件
cloud139 mv /old.txt /existing-directory/

# 移动多个文件到目录
cloud139 mv /file1.txt /file2.txt /folder/

# 目标目录已有同名文件时仍提交移动
cloud139 mv /file.txt /folder/ -f
```

### cp

复制文件或目录。一次复制多个条目时，共用预检期间已读取的目录分页。

```bash
cloud139 cp <源路径...> <目标路径> [-f]
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 源路径 | - | 是 | 源文件或目录路径；个人盘支持多个，用空格分隔 |
| 目标路径 | - | 是 | 必须是已有目录，不能是文件或缺失路径 |
| --force | -f | 否 | 目标目录已有同名文件时，仍提交复制。涉及目录的同名冲突会报错 |

**示例：**

```bash
# 复制单个文件到指定目录
cloud139 cp /file.txt /backup/

# 复制多个文件到目录
cloud139 cp /file1.txt /file2.txt /backup/

# 目标目录已有同名文件时仍提交复制
cloud139 cp /file.txt /backup/ -f
```

### rename

重命名文件或目录。

```bash
cloud139 rename [-f] <源路径> <新名称>
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 源路径 | - | 是 | 源文件或目录路径 |
| 新名称 | - | 是 | 新名称 |
| --force | -f | 否 | 新名称已被其他文件使用时，仍提交重命名。涉及目录的同名冲突会报错 |

**示例：**

```bash
# 重命名文件
cloud139 rename /oldname.txt newname.txt

# 重命名目录
cloud139 rename /folder/old newname
```

### sync

在本地和云端之间单向同步目录，也可将本地单个文件同步到云端目录。云端路径使用 `cloud:` 前缀，例如 `cloud:/backup`，云端同步根目录须已存在。

```bash
cloud139 sync <源路径> <目标路径> [选项]
```

**参数说明：**

| 参数 | 简写 | 必填 | 说明 |
|------|------|------|------|
| 源路径 | - | 是 | 本地路径或云端目录 |
| 目标路径 | - | 是 | 本地路径或云端路径 |
| --recursive | -r | 否 | 递归同步子目录，空目录也会同步 |
| --dry-run | -n | 否 | 预览同步计划。扫描前仍可能按需续期凭据 |
| --delete | - | 否 | 源须为目录。同步成功后清理目标中多余的文件和空目录。与 `--verify` 同用时，要求同步范围内至少有一个源文件且只清理文件 |
| --exclude | - | 否 | 排除匹配的路径（glob 模式），可多次指定 |
| --jobs | -j | 否 | 同时传输的文件数，范围 1 到 32。默认 4，校验模式固定为 1 |
| --verify | - | 否 | 仅支持本地到云端，使用 SHA-256 校验内容并修复不一致的文件 |

**示例：**

```bash
# 递归同步到云端
cloud139 sync ./backup cloud:/backup -r

# 预览云端到本地的同步计划
cloud139 sync cloud:/photos ./photos -r -n

# 校验备份内容，更新成功后清理多余文件并保存报告
cloud139 sync ./backup cloud:/backup -r --verify --delete --format json > sync-report.json
```

替换与清理规则、请求级重试范围、退出码和 JSON 报告字段见 [同步与清理](docs/directory-operations.md#同步与清理)。

## 配置文件

登录成功后，配置信息默认保存到当前工作目录的 `cloud139rc.toml`。

指定 `--config <PATH>` 时，CLI 只读取该路径，`login` 也写到该路径。省略该选项时，CLI 先查找当前目录下的 `cloud139rc.toml`，文件不存在时再查找 `~/.config/cloud139/cloud139rc.toml`。已找到的配置无效时，命令会报错。

### 配置文件结构

```toml
authorization = "..."
account = "13800138000"
storage_type = "personal_new"
custom_upload_part_size = 0
personal_cloud_host = "https://personal-kd-njs.yun.139.com/hcy"
refresh_token = "..."
token_expire_time = 1775454807088
```

### 字段说明

| 字段 | 类型 | 说明 |
|------|------|------|
| `authorization` | String | 授权Token，用于API请求认证 |
| `account` | String | 登录账号（手机号） |
| `storage_type` | String | 必填，个人云使用 `personal_new` |
| `custom_upload_part_size` | Number | 自定义分片大小（字节），0表示使用默认值 |
| `personal_cloud_host` | String | 个人云 API 服务器地址，登录成功时写入 |
| `refresh_token` | String | 刷新Token，用于自动续期 |
| `token_expire_time` | Number | Token过期时间（毫秒时间戳） |

## 以 crate 形式使用

在 Rust 项目的 `Cargo.toml` 中加入 [cloud139](https://crates.io/crates/cloud139)。库要求 Rust 1.88 或更高版本，异步接口在 Tokio 运行时中调用。详见 [API 文档](https://docs.rs/cloud139/)。

```toml
[dependencies]
cloud139 = "5"
futures-util = "0.3"  # 用于下方的流式读取示例
tokio = { version = "1", features = ["macros", "rt"] }
```

以下示例读取 `cloud139 login` 生成的配置，并列出云盘目录的第一页。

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

`Cloud139` 可以直接克隆并交给 `tokio::spawn`，各副本共享配置和连接池。进入任务后再调用 `client.personal()`，获得借用账号的 `PersonalDrive<'_>`，复用连接池和进度工厂。需要自定义超时时可用 `Cloud139::builder(config).connect_timeout(...).read_timeout(...).build()?`。配置和操作选项可以从 `Default` 开始构造。匹配标有 `#[non_exhaustive]` 的枚举时请保留兜底分支，解构可扩展字段时使用 `..`。

`list` 默认返回第一页的至多 100 个条目，并遍历服务端分页计算总数。指定页码时设置 `ListOptions` 的 `page` 和 `page_size`，再传给 `list_with_options`。递归列表使用 `list_recursive`。

只需浏览前几页时，使用 `cloud.list_pages("/", 100, ThumbnailMode::None).await?`，按需调用 `next_page().await?`，直到返回 `None`。`metadata(path)` 获取单个条目。列表和元数据中的文件标识 `item.id` 可配合 `open_file_by_id(&id, options)` 在同一账号下重复读取，省去按路径逐级查询。

上传和下载的本地参数可以直接传 `Path` 或 `PathBuf`。上传目录时，设置 `UploadOptions::default()` 的 `contents_only` 字段可只上传目录内容。`DownloadOptions::to_path(path).with_recursive()` 可将远端目录内容下载到指定的本地目录。复制、移动和重命名默认拒绝同名冲突，需要允许同名文件时向对应的 `*_with_options` 方法传入 `ConflictOptions::allow_file_conflict()`。递归移入回收站使用 `remove_with_options(path, RemoveOptions::recursive())`，递归创建父目录使用 `mkdir_all`。操作失败时可通过 `ClientError` 的 `is_timeout()`、`is_not_found()`、`is_transient()`、`http_status()` 和 `api_code()` 判断原因。创建上传任务等写操作可能已生效，重试前应先核实结果。

使用 `Cloud139::new(config)?.with_progress(make_progress)` 可为上传、下载和同步配置同一个进度工厂。工厂接收文件路径和大小，并为每个文件返回可选的 `Arc<dyn TransferProgress>`。文件操作成功和失败分别调用 `finish` 和 `fail`。通过 `sync::SyncRequest::new` 传入本地和云端的 `SyncEndpoint`。可用 `plan_sync` 检查计划的 `actions()`，再用 `execute()` 执行。普通同步可使用 `SyncOptions::with_action_callback` 接收已成功执行的操作。同步返回 `Ok` 时仍可能有部分条目失败，请用 `SyncOutcome::is_success()` 或 `failed()` 检查，再用 `as_summary()` 或 `as_report()` 读取结果。

`auth::login` 用 Token 获取配置，`auth::refresh_token_if_due` 在达到续期条件时返回更新后的配置。调用方通过 `Config::save_to` 写回。库通过 `log` 发出日志，多个进程读改写同一份配置文件时由调用方协调。

### 按需获取缩略图

`list` 默认不请求缩略图。`list_with_options` 使用 `ThumbnailMode::Standard` 请求 Small 和 Large，使用 `WithOriginal` 可额外请求 Original。目录条目和递归列表的缩略图始终为空。

```rust
use cloud139::{ClientError, PersonalDrive, ListOptions, ThumbnailMode};

async fn previews(cloud: PersonalDrive<'_>) -> Result<(), ClientError> {
    let options = ListOptions::default().with_thumbnails(ThumbnailMode::Standard);
    for item in cloud.list_with_options("/照片", options).await?.items {
        if let Some(_url) = item.thumbnails.preferred() {
            // 将临时地址交给有权访问该文件的界面，避免写入日志。
        }
    }
    Ok(())
}
```

`preferred()` 优先选大图，其次选小图。也可通过 `small()`、`large()` 和 `original()` 单独读取各规格。签名地址失效后重新列目录获取。

### 流式上传

`upload_stream` 接受 Tokio 的 `AsyncRead`，目标路径包含文件名，父目录必须存在。创建上传任务要提供准确的总字节数和十六进制 SHA-256。服务端确认秒传时直接使用该摘要对应的文件，可能不读取输入，调用方应先确认摘要可信。

```rust
use cloud139::{ClientError, PersonalDrive};

async fn upload(cloud: PersonalDrive<'_>) -> Result<(), ClientError> {
    let data = b"abc";
    let sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    cloud.upload_stream("/example.txt", data.as_slice(), 3, sha256, Default::default()).await
}
```

普通上传只缓存当前分片，分片重试不会回退输入。默认每片 8 MiB，`custom_upload_part_size` 可调整至最多 100 MiB。输入需在声明长度处结束。长度或摘要不符时，库不会提交最后一片或调用完成接口，云端可能保留未完成的上传任务。

### 流式读取文件

`open_file(path)` 打开整个文件。`open_file_with_options` 支持一个从零开始的字节区间，可使用 `range(2..=5)`、`from_offset(1024)` 或 `suffix(4096)`。返回的 `OpenedFile` 实现了 `Stream<Item = Result<Bytes, ClientError>>`，按需读取，不写入磁盘。丢弃流即可停止读取。进度和重试由调用方管理。

```rust
use cloud139::{ClientError, PersonalDrive, OpenFileOptions};
use futures_util::StreamExt;

async fn preview(cloud: PersonalDrive<'_>) -> Result<(), ClientError> {
    let mut file = cloud.open_file_with_options(
        "/video.mp4", OpenFileOptions::range(0..=4095),
    ).await?;
    let Some(range) = file.content_range() else {
        // 云端忽略了 Range，返回的是整文件。本例停止读取。
        return Ok(());
    };
    println!("实际区间 {} 到 {}", range.start, range.end);
    while let Some(chunk) = file.next().await {
        println!("收到 {} 字节", chunk?.len());
    }
    Ok(())
}
```

`content_length()` 表示本次响应的预期长度，`total_size()` 表示整个文件大小，未知时返回 `None`。转发给 HTTP 客户端前请检查实际区间。无效区间返回 `ClientError::InvalidRange`，云端返回 416 时可匹配 `ClientError::RangeNotSatisfiable { total_size, .. }`。读取过程中也可能返回错误。

### 从 4.x 升级到 5.0

- `Cloud139` 负责账号配置、连接和进度。个人云操作统一迁移到 `PersonalDrive`，例如将 `client.list("/")` 改为 `client.personal().list("/")`。删除前的路径检查使用 `PersonalDrive::validate_remove_path`。仍只支持 `personal_new`。
- 移除 `Config::use_large_thumbnail`，改用 `ListOptions::thumbnails`。旧 TOML 中的该字段会被忽略，下次保存时自动移除。
- `FileItem::size` 改为 `Option<u64>`，`modified` 改为 `Option<chrono::DateTime<chrono::Utc>>`。时间缺失或无法解析时为 `None`，没有时区的时间按 UTC 处理。CLI 的 `ls` 对带偏移量的时间也统一显示 UTC。
- `Config`、`RefreshOptions`、列表结果、同步操作和报告明细等类型标记为 `#[non_exhaustive]`。配置和选项可以先调用 `default()` 再设置字段。解构可扩展结构体和枚举变体时使用 `..`，匹配可扩展枚举时保留通配分支。列表结果不再支持直接判等。
- `SyncOptions::print_actions` 和 `sync::format_action_line` 已移除。程序可通过 `with_action_callback` 接收操作，预览时遍历 `SyncPlan::actions()`。文本格式由 CLI 处理。
- `ClientError::Api` 和 `ApiTransient` 携带 `ApiError`。优先使用错误查询方法，底层网络、解析和后台任务错误可通过 `std::error::Error::source` 查看。配置解析错误只保留定位信息，以免泄露凭据。
- 读写配置时使用 `Config::load_from_path`、`Config::from_toml` 和 `Config::save_to`。CLI 用于加锁写回的辅助函数已移出默认公开接口。

## 发布版本（维护者）

[持续集成](.github/workflows/ut.yml) 会用 Rust 1.88 单独检查库，在稳定版检查公开文档、默认特性和打包后的下游项目。首次打出稳定版 `v5.x.y` 标签后，后续改动将通过 [cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks-action) 与最新稳定版 5.x 标签比较。`cli-support` 仅供仓库内的 CLI 协调配置文件锁和写回，默认关闭。

推送与工作区版本一致的标签（如 `v5.0.0`）会触发 [Release](.github/workflows/release.yml)。工作流检查版本、运行测试和发布演练，待全部 CLI 平台构建并上传 GitHub Release 后，再发布 `cloud139` 库。CLI 仍通过 GitHub Releases 分发。

1. 首次发布前，在 [crates.io](https://crates.io/settings/profile) 验证邮箱，在 [API tokens](https://crates.io/settings/tokens) 创建允许发布新 crate 的短期令牌。请勿将令牌写入仓库或日志。
2. 在 [GitHub Environments](https://github.com/Cnotech/cloud139/settings/environments) 创建 `crates-io` 环境，限制到发布标签 `v*`，将令牌保存为环境密钥 `CARGO_REGISTRY_TOKEN`。
3. 提交并推送代码，确认主分支检查通过，再创建并推送对应版本标签。可在本地先运行 `cargo publish --dry-run --locked -p cloud139 --registry crates-io`。
4. 首次发布成功后，建议在 crate 设置中启用 [Trusted Publishing](https://crates.io/docs/trusted-publishing)。填写仓库 `Cnotech/cloud139`、工作流文件名 `release.yml`、环境 `crates-io`，然后删除环境密钥并撤销首次使用的令牌。没有该密钥时，工作流自动使用 GitHub OIDC 换取短期凭据。
