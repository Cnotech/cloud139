# cloud139

中国移动云盘的非官方命令行工具和 Rust 库，支持文件管理、上传下载和单向同步等能力。
> 当前仅实现了个人云（`personal_new`）存储能力。

## 快速开始

### 安装

#### 通过 Cargo 安装

```sh
cargo install cloud139-cli
cloud139 --version
```

#### 通过预构建二进制安装
从 [GitHub Releases](https://github.com/Cnotech/cloud139/releases) 下载对应平台的压缩包，解压后将可执行文件所在目录加入 `PATH`。

#### 从源码构建安装
见[开发命令](https://github.com/Cnotech/cloud139/blob/main/docs/commands.md)。

### 登录

#### 方式一：扫码登录

```sh
# 在终端显示登录二维码
cloud139 login qrcode
```

用中国移动云盘 App 或微信扫码，二维码有效期为 5 分钟。终端会根据窗口大小排版，检测到扫码后收起二维码，提示在手机上确认。请勿分享二维码或终端截图。

#### 方式二：Token 登录

1. 登录[移动云盘网页版](https://yun.139.com/)，打开浏览器开发者工具。
2. 在「应用（Application）」→「存储（Storage）」→「Cookie」中选择 `https://yun.139.com`，复制 `authorization` 的值（不包含 `Basic ` 前缀）。
3. 将下面的 `<TOKEN>` 替换为复制的值。

```sh
# 验证网页版 Token 并保存配置
cloud139 login -t "<TOKEN>"
```

两种方式都在校验通过并保存配置后显示配置文件路径。验证 Token 耗时较长时，终端会显示临时等待提示。

## 常用命令

> 运行 `cloud139 --help` 可以查看命令列表、运行 `cloud139 <命令> --help` 查看单个命令的帮助。

| 操作 | 示例 |
| --- | --- |
| 查看账号云空间容量和使用率 | `cloud139 quota` |
| 创建目录 | `cloud139 mkdir -p /backup/photos` |
| 列出目录 | `cloud139 ls /backup` |
| 搜索整个个人云 | `cloud139 search 合同` |
| 搜索指定目录及子目录 | `cloud139 search -p 1 -s 50 .pdf /backup` |
| 上传文件到已有云端目录 | `cloud139 upload ./photo.jpg /backup/photos/` |
| 上传时指定云端文件名 | `cloud139 upload ./photo.jpg /backup/cover.jpg` |
| 下载文件 | `cloud139 download /backup/photos/photo.jpg` |
| 只获取文件下载直链 | `cloud139 download --get-url /backup/photos/photo.jpg` |
| 复制多个文件 | `cloud139 cp /b.txt /c.txt /backup` |
| 移动文件 | `cloud139 mv /a.txt /backup` |
| 重命名 | `cloud139 rename /backup/a.txt notes.txt` |
| 移到回收站 | `cloud139 rm /backup/notes.txt` |
| 从云端同步目录 | `cloud139 sync -r cloud:/backup/photos ./photos` |

`cloud139 quota` 在终端用进度条显示已用容量占比，下方以 GB 显示已使用容量和总量。窄屏无框时，宽度足够会在已使用容量前保留 ☁️。重定向时输出纯文本。使用 `cloud139 quota --format json` 获取总容量 `totalBytes`、已用容量 `usedBytes` 和剩余容量 `freeBytes`。云端按 MiB 统计，命令将结果换算为字节。单文件上传限制由服务端另行判断。

`rm` 先检查云端目标。删除目录必须加 `-r`，否则直接提示缺少参数。文本终端用 🗑️ 标记确认框或单行询问。看到 `[y/N]` 后，按 `y` 或 `Y` 立即确认，按 `n` 或回车取消。脚本可用 `-y` 或 `--yes` 跳过询问。

`sync -n` 和 `sync -n --verify` 都在预览中列出冲突，成功生成预览时返回 0。执行结果区分部分完成和全部失败。扫描或执行失败返回 1，参数错误返回 2。

`sync` 要求远程目录已存在。向 `cloud:/backup` 同步时，若提示“远程目录 /backup 不存在”，可先运行 `cloud139 mkdir -p /backup`。

上传和下载的单行进度在宽度允许时保留 ☁️ 和 💻，空间不足时优先显示方向和进度。

`download --get-url` 默认只向标准输出写一行直链，不下载文件。仅支持单个文件，不能同时指定 `-r` 或本地路径。直链可能包含临时签名，请勿公开分享。

`rename` 确认源存在且名称相同时显示“名称未变”，JSON 和 NDJSON 的结果状态为 `unchanged`。目录上传失败时逐个文件列出原因和对应建议，适用于所有失败项的建议只显示一次。

出错时，终端用 `❌ 错误` 标明操作对象和失败原因，有对应操作建议时在下一行显示 `💡 提示`。错误和提示均写入标准错误。设置 `NO_EMOJI=1` 可隐藏图标，`NO_COLOR=1` 可关闭颜色。详见[错误和提示](docs/cli-output.md#错误和提示)。

完整参数和示例见[命令参考](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md)。

`search` 按名称搜索文件和目录，默认返回第一页，每页 100 项。文本终端没有匹配时显示“🔎 未找到匹配项”。结果包含完整云端路径，可复制给 `cloud139 download`。下载目录时加 `-r`。详见[搜索与下载](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md#search)。

上传单个文件时，`upload` 的第二个参数可以是云端目录或文件路径。已有目录会保留本地文件名。目标不存在时，不带尾部 `/` 的路径会用作新文件名，父目录须已存在。只想上传到目录时，请在末尾加 `/`，避免目录名拼错时创建同名文件。上传本地目录时，目标始终按目录处理。

普通 `ls` 和 `search` 的页码、每页数量必须大于 0，否则返回 2。`ls -R` 忽略分页参数。

`cloud139 ls --format json /backup` 的 `items[].path` 是每个文件或目录的完整云端路径。递归列表、`-o` 导出和 NDJSON 的 `list_entry.entry.path` 也提供此字段。

`ls` 和 `search` 的文本输出默认按北京时间（UTC+8）显示修改时间。JSON、NDJSON 和 `-o` 导出的 `modified` 使用 UTC。

在终端中，列表按窗口宽度排版，`sync -n` 用圆角边框展示同步方向、变更和统计。宽度不足时优先保留完整路径。传输进度在标准错误中原地刷新。上传和下载的剩余时间固定在进度框右侧。目录传输和同步在文件切换时保留进度框。重定向 `ls` 或 `search` 时，每行用制表符分隔大小、修改时间和完整云端路径，目录以 `/` 结尾。旧脚本若依赖固定列宽或 `d` 前缀，请改用 `--format json`。详见[控制台输出规范](https://github.com/Cnotech/cloud139/blob/main/docs/cli-output.md)。

在支持的终端中，耗时命令还会自动显示[终端原生进度](docs/cli-output.md#终端原生进度)。上传、下载和普通同步按已知总字节数报告百分比，其他等待阶段显示忙碌状态。重定向标准错误或使用 JSON、NDJSON 时关闭此功能。

## 全局选项

| 参数 | 默认值 | 用途 |
| --- | --- | --- |
| `-c, --config <路径>` | 自动查找 | 只读写指定配置文件 |
| `--format <类型>` | `text` | `text` 输出易读文本，`json` 输出一份 JSON 结果，`ndjson` 每行输出一个 JSON 事件 |
| `-v, --verbose <级别>` | `info` | `info` 显示结果和必要诊断，`debug` 额外显示调试日志。此选项放在子命令前。|
| `--log-file <路径>` | 不写文件 | 写入调试日志 |

所有格式都将诊断信息写入标准错误。设置 `NO_COLOR=1` 关闭颜色，`NO_EMOJI=1` 关闭装饰性图标。详见[日志与输出](https://github.com/Cnotech/cloud139/blob/main/docs/logging.md#标准输出格式)。

## 配置文件

默认情况下，CLI 优先使用当前目录下的 `cloud139rc.toml`，如果不存在则使用 `~/.config/cloud139/cloud139rc.toml`。可以通过 `-c <路径>` 或 `--config <路径>` 指定自定义配置文件路径。

> 执行非登录命令前，CLI 会检查凭据的有效期并尝试自动续期，如果需要在 CI 或 docker 等场景下使用请考虑给配置文件启用读写权限。

## 以 crate 形式使用

文件操作遇到多条路径时，`ClientError::Context` 会在 `message` 中指出出错的路径，在 `source` 中保留原始错误。判断路径是否缺失可用 `error.is_not_found()`。处理同名冲突时，普通文件的 `ForceRequired` 可能位于 `Context` 内，涉及目录的冲突则返回 `DirectoryConflict`，允许同名文件也无法继续。

需要 Rust 1.88 或更高版本及 Tokio 运行时。在 `Cargo.toml` 中添加 [`cloud139`](https://crates.io/crates/cloud139) 和 Tokio 依赖。

```toml
[dependencies]
cloud139 = "5"
tokio = { version = "1", features = ["macros", "rt"] }
```

```rust,no_run
use cloud139::{Cloud139, Config, EntryKind};
use std::path::Path;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load_from_path(Path::new("cloud139rc.toml"))?;
    let client = Cloud139::new(config)?;
    let quota = client.quota().await?;
    println!("剩余云空间 {} 字节", quota.free_bytes);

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
