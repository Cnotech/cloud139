use clap::{Parser, Subcommand, ValueEnum};
use cloud139::sync::MAX_JOBS;
use std::net::IpAddr;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "cloud139")]
#[command(about = "中国移动云盘命令行工具", long_about = None)]
#[command(version)]
#[command(
    after_help = "示例\n  cloud139 login qrcode\n  cloud139 ls /\n  cloud139 search foo\n  cloud139 -v debug ls /"
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Commands,

    /// 日志级别，放在子命令前。默认 info，使用 debug 查看请求诊断
    #[arg(short, long, default_value = "info")]
    pub(crate) verbose: String,

    /// 标准输出格式
    #[arg(long, global = true, value_enum, default_value = "text")]
    pub(crate) format: OutputFormat,

    /// 指定配置文件路径 (覆盖默认查找顺序)
    #[arg(short, long, global = true, value_name = "PATH")]
    pub(crate) config: Option<PathBuf>,

    /// 调试日志文件或目录。目录内自动新建 .log 文件，新目录以 / 结尾
    #[arg(long, global = true, value_name = "PATH")]
    pub(crate) log_file: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub(crate) enum OutputFormat {
    #[default]
    Text,
    Json,
    Ndjson,
}

#[derive(Subcommand)]
pub(crate) enum Commands {
    /// 管理本人发出的分享或打开分享链接
    #[command(subcommand)]
    Share(ShareCommand),
    /// 清理本机运行数据和可选的登录配置，无需登录或联网
    ///
    /// 默认选择全部实例的任务记录、同步规则及基线。两处默认配置需手动勾选。
    /// 仅支持交互式文本终端，删除前再次确认。不会删除云端文件或本地同步文件。
    /// 不接受 --config，不写入 --log-file。
    Clean,
    /// 浏览个人云，或启动独立交互服务
    Interactive(InteractiveArgs),
    /// 扫码或使用 Token 登录并保存配置
    ///
    /// 优先更新当前目录已有的 cloud139rc.toml，否则保存到 ~/.config/cloud139/cloud139rc.toml。
    /// 无法确定用户目录或首次创建用户配置失败时，警告并改存到当前目录。指定 --config 时只写入指定路径。
    Login(LoginArgs),
    /// 查询账号云空间的已使用容量、总量和使用率
    ///
    /// 终端框内在进度条上方显示当前用户名。进度条显示使用率。
    /// 已使用容量以 GB 显示，总容量超过 1 TB 时用 TB，否则用 GB。
    /// 重定向时只输出已使用容量、总量和使用率三行纯文本。
    /// 使用 --format json 获取精确字节数和剩余容量。
    #[command(after_help = "示例\n  cloud139 quota\n  cloud139 quota --format json")]
    Quota,
    /// 列出文件和目录
    Ls(ListArgs),
    /// 按名称搜索个人云中的文件和目录
    Search(SearchArgs),
    /// 上传文件和目录
    Upload(UploadArgs),
    /// 下载文件和目录，或获取单个文件的下载直链
    Download(DownloadArgs),
    /// 删除文件和目录
    Rm(DeleteArgs),
    /// 创建目录
    Mkdir(MkdirArgs),
    /// 移动文件和目录
    Mv(MvArgs),
    /// 复制文件和目录
    Cp(CpArgs),
    /// 重命名文件和目录
    Rename(RenameArgs),
    /// 同步本地目录和云端目录
    Sync(SyncArgs),
}

/// 分享管理子命令。
#[derive(Subcommand)]
pub(crate) enum ShareCommand {
    /// 合并同级文件和目录，创建一条分享
    Create {
        /// 个人云路径，不能包含根或固定目录
        #[arg(required = true)]
        paths: Vec<String>,
        /// 期限，默认长期
        #[arg(long, value_enum, default_value = "forever")]
        expires: ShareExpiry,
        /// 创建无需提取码的分享，默认需要提取码
        #[arg(long)]
        no_code: bool,
    },
    /// 列出本人发出的分享，不展示链接和码
    Ls(Pagination),
    /// 按分享 ID 取回链接和提取信息
    Show { id: String },
    /// 只读浏览分享的一层目录，可粘贴单链接文案
    Open {
        /// 官方分享链接或文案
        link: String,
        /// 分享内的绝对目录路径
        #[arg(long, default_value = "/")]
        path: String,
        /// 四位提取码，可能保留在命令历史中
        #[arg(long, conflicts_with = "code_stdin")]
        code: Option<String>,
        /// 标准输入读取一行提取码
        #[arg(long)]
        code_stdin: bool,
        #[command(flatten)]
        page: Pagination,
    },
    /// 撤销一条或多条本人发出的分享，保留云盘原件
    Cancel {
        /// 分享 ID，来自 share ls
        #[arg(required = true)]
        ids: Vec<String>,
        /// 确认取消分享
        #[arg(short, long, required = true)]
        yes: bool,
    },
}
#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum ShareExpiry {
    Forever,
    #[value(name = "7d")]
    Week,
    #[value(name = "1d")]
    Day,
}
#[derive(clap::Args, Clone, Copy)]
pub(crate) struct Pagination {
    /// 页码，从 1 开始
    #[arg(short, long, default_value_t = 1)]
    pub page: usize,
    /// 每页条数，范围 1 到 100
    #[arg(short = 's', long, default_value_t = 100)]
    pub page_size: usize,
}
impl Commands {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Interactive(_) => "interactive",
            Self::Login(_) => "login",
            Self::Share(_) => "share",
            Self::Quota => "quota",
            Self::Ls(_) => "ls",
            Self::Search(_) => "search",
            Self::Upload(_) => "upload",
            Self::Download(_) => "download",
            Self::Rm(_) => "rm",
            Self::Mkdir(_) => "mkdir",
            Self::Mv(_) => "mv",
            Self::Cp(_) => "cp",
            Self::Rename(_) => "rename",
            Self::Sync(_) => "sync",
        }
    }
}

#[derive(Parser)]
#[command(
    after_help = "示例\n  cloud139 search foo\n  cloud139 search -p 2 -s 50 .txt /dir\n  cloud139 download '/dir/foo bar.txt' ./\n  cloud139 download -r /dir/subdir ./"
)]
pub(crate) struct SearchArgs {
    /// 名称关键词，包含空格时请加引号
    pub(crate) keyword: String,

    /// 搜索目录，包含所有子目录
    #[arg(default_value = "/")]
    pub(crate) path: String,

    /// 页码，从 1 开始
    #[arg(short, long, default_value_t = 1)]
    pub(crate) page: i32,

    /// 每页数量，范围 1 到 100
    #[arg(short = 's', long, default_value_t = 100)]
    pub(crate) page_size: i32,

    /// 将本页结果另存为 JSON 文件
    #[arg(short, long)]
    pub(crate) output: Option<PathBuf>,
}

#[derive(Parser, Debug, Clone)]
#[command(after_help = "示例\n  cloud139 cp /dir/foo.txt /dir2")]
pub(crate) struct CpArgs {
    #[arg(required = true, help = "源文件或目录路径（支持多个，用空格分隔）")]
    pub(crate) source: Vec<String>,

    #[arg(help = "目标目录")]
    pub(crate) target: String,

    #[arg(
        short,
        long,
        help = "目标目录已有同名文件时，仍提交复制。涉及目录的同名冲突会报错"
    )]
    pub(crate) force: bool,
}

#[derive(Parser, Debug)]
#[command(
    after_help = "示例\n  cloud139 rm /dir/foo.txt\n  cloud139 rm -r /dir/subdir\n  cloud139 rm --yes /dir/foo.txt"
)]
pub(crate) struct DeleteArgs {
    #[arg(short = 'r', long, help = "允许将目录及其内容一并移入回收站")]
    pub(crate) recursive: bool,

    #[arg(help = "远程文件或目录路径")]
    pub(crate) path: String,

    #[arg(short, long, help = "跳过删除确认（终端中按 y 确认，默认取消）")]
    pub(crate) yes: bool,
}

#[derive(Parser, Debug)]
#[command(
    after_help = "示例\n  cloud139 download '/dir/foo bar.txt' ./\n  cloud139 download -r /dir/subdir ./\n  cloud139 download --get-url '/dir/foo bar.txt'"
)]
pub(crate) struct DownloadArgs {
    #[arg(long, help = "允许覆盖本地同名可写文件，默认拒绝覆盖")]
    pub(crate) overwrite: bool,

    #[arg(short = 'r', long, help = "递归下载目录，保留空目录")]
    pub(crate) recursive: bool,

    #[arg(
        long,
        conflicts_with_all = ["recursive", "local_path","overwrite"],
        help = "仅打印单个文件的下载直链，不下载文件。不能与 -r、--overwrite 或本地路径同时使用"
    )]
    pub(crate) get_url: bool,

    #[arg(help = "远程文件或目录路径")]
    pub(crate) remote_path: String,

    #[arg(help = "本地保存路径（默认保存到当前目录的同名文件）")]
    pub(crate) local_path: Option<String>,
}

#[derive(Parser, Debug, Clone)]
#[command(
    after_help = "示例\n  cloud139 ls /dir\n  cloud139 ls -p 2 -s 50 /dir\n  cloud139 ls --format json /dir\n  cloud139 ls -R -o files.json /dir"
)]
pub(crate) struct ListArgs {
    #[arg(short = 'R', long, help = "递归列出所有目录及全部分页")]
    pub(crate) recursive: bool,

    #[arg(default_value = "/", help = "远程目录路径")]
    pub(crate) path: String,

    #[arg(short, long, default_value = "1", help = "页码")]
    pub(crate) page: i32,

    #[arg(short = 's', long, default_value = "100", help = "每页数量")]
    pub(crate) page_size: i32,

    #[arg(short, long, help = "将列表另存为 JSON 文件")]
    pub(crate) output: Option<String>,
}

#[derive(Parser)]
#[command(subcommand_negates_reqs = true, arg_required_else_help = true)]
#[command(
    override_usage = "cloud139 login qrcode [OPTIONS]\n       cloud139 login -t <TOKEN> [OPTIONS]",
    after_help = "示例\n  cloud139 login qrcode\n  cloud139 login -t <TOKEN>\n\n请勿分享二维码、Token 或配置文件。"
)]
pub(crate) struct LoginArgs {
    #[command(subcommand)]
    pub(crate) method: Option<LoginMethod>,

    /// 从网页版获取的 Base64 Token，可带 Basic 前缀
    #[arg(short, long, required = true)]
    pub(crate) token: Option<String>,
}

#[derive(Subcommand)]
pub(crate) enum LoginMethod {
    /// 在终端显示二维码，使用中国移动云盘 App 或微信扫码确认
    ///
    /// 二维码有效期为 5 分钟。标准错误需要连接终端。扫码后二维码收起，请在手机上确认登录，随后自动验证登录信息。
    #[command(name = "qrcode")]
    QrCode,
}

#[derive(Parser, Debug, Clone)]
#[command(after_help = "示例\n  cloud139 mkdir -p /dir/subdir")]
pub(crate) struct MkdirArgs {
    #[arg(short = 'p', long, help = "递归创建父目录；已有目录成功，同名文件报错")]
    pub(crate) parents: bool,

    #[arg(help = "新目录路径，格式: /父目录/新目录名")]
    pub(crate) path: String,
}

#[derive(Parser, Debug, Clone)]
#[command(after_help = "示例\n  cloud139 mv /dir/foo.txt /dir2")]
pub(crate) struct MvArgs {
    #[arg(required = true, help = "源文件或目录路径（支持多个，用空格分隔）")]
    pub(crate) source: Vec<String>,

    #[arg(help = "必须是已有目标目录")]
    pub(crate) target: String,

    #[arg(
        short,
        long,
        help = "目标目录已有同名文件时，仍提交移动。涉及目录的同名冲突会报错"
    )]
    pub(crate) force: bool,
}

#[derive(Parser, Debug, Clone)]
#[command(after_help = "示例\n  cloud139 rename /dir/foo.txt bar.txt")]
pub(crate) struct RenameArgs {
    #[arg(help = "源文件或目录路径")]
    pub(crate) source: String,

    #[arg(help = "新名称")]
    pub(crate) target: String,

    #[arg(
        short,
        long,
        help = "新名称已被其他文件使用时，仍提交重命名。涉及目录的同名冲突会报错"
    )]
    pub(crate) force: bool,
}

fn parse_jobs(value: &str) -> Result<usize, String> {
    let jobs = value
        .parse::<usize>()
        .map_err(|_| "并发数量必须为正整数".to_string())?;
    if !(1..=MAX_JOBS).contains(&jobs) {
        return Err(format!("并发数量必须介于 1 和 {MAX_JOBS} 之间"));
    }
    Ok(jobs)
}

#[derive(Parser, Debug, Clone)]
#[command(
    after_help = "示例\n  cloud139 sync -rn ./local cloud:/remote\n  cloud139 sync -r cloud:/remote ./local"
)]
pub(crate) struct SyncArgs {
    #[arg(help = "源路径，本地路径或 cloud:/remote/path")]
    pub(crate) src: String,

    #[arg(help = "目标路径，本地路径或 cloud:/remote/path")]
    pub(crate) dest: String,

    #[arg(short = 'r', long, help = "递归同步子目录，空目录也会同步")]
    pub(crate) recursive: bool,

    #[arg(short = 'n', long, help = "只预览同步计划")]
    pub(crate) dry_run: bool,

    #[arg(long, help = "删除目标中源没有的文件或空目录")]
    pub(crate) delete: bool,

    #[arg(
        long,
        requires = "recursive",
        help = "递归上传时允许用文件替换同名云端目录，原目录及其内容移入回收站"
    )]
    pub(crate) replace_directories: bool,

    #[arg(long, value_name = "PAT", help = "排除匹配的路径，可多次指定")]
    pub(crate) exclude: Vec<String>,

    #[arg(short = 'j', long, default_value_t = 4, default_value_if("verify", "true", Some("1")),
        value_parser = parse_jobs, help = format!("同时传输的文件数，范围 1 到 {MAX_JOBS}。默认 4，--verify 固定为 1"))]
    pub(crate) jobs: usize,

    #[arg(long, help = "校验内容并修复不一致的文件")]
    pub(crate) verify: bool,
    #[arg(
        long,
        value_name = "秒",
        default_value_t = 0,
        help = "文件稳定期，0 仍检查占用和文件版本"
    )]
    pub(crate) stable_for: u32,
    #[arg(
        long,
        value_name = "秒",
        default_value_t = 15,
        help = "全部暂缓文件共享的额外等待时间，0 不等待，预览始终不等待"
    )]
    pub(crate) wait: u32,
}

#[derive(Parser, Debug, Clone)]
#[command(
    after_help = "单文件上传到已有目录时沿用本地文件名。目标以 / 结尾时目录必须存在，否则可指定文件名，父目录必须存在。\n上传目录时，目标始终按目录处理，自动创建缺失目录。单个文件失败后仍会处理其余文件，有文件上传失败时退出码为 1。单文件大小上限因账号而异。\n\n示例\n  cloud139 upload foo.txt /dir/\n  cloud139 upload foo.txt /dir/bar.txt\n  cloud139 upload ./local/ /dir"
)]
pub(crate) struct UploadArgs {
    #[arg(help = "本地文件或目录；目录末尾 / 表示仅上传内容，否则包含目录本身")]
    pub(crate) local_path: String,

    #[arg(
        default_value = "/",
        help = "云端目标路径。单文件可指定文件名，末尾 / 表示目录"
    )]
    pub(crate) remote_path: String,

    #[arg(
        short,
        long,
        help = "允许上传同名文件，由云端为新文件分配名称。文件与目录同名时会报错"
    )]
    pub(crate) force: bool,
}

#[derive(Parser)]
#[command(
    after_help = "示例\n  cloud139 interactive\n  cloud139 interactive --server\n  cloud139 interactive --connect 127.0.0.1:12345 --token TOKEN"
)]
pub(crate) struct InteractiveArgs {
    /// 启动不需要终端的交互服务
    #[arg(long, conflicts_with = "connect")]
    pub(crate) server: bool,

    /// 连接指定交互服务
    #[arg(
        long,
        value_name = "HOST:PORT",
        requires = "token",
        conflicts_with = "config"
    )]
    pub(crate) connect: Option<String>,

    /// 服务监听地址，默认为 127.0.0.1
    #[arg(long, requires = "server", value_name = "ADDR")]
    pub(crate) bind: Option<IpAddr>,

    /// 服务监听端口，默认由系统分配
    #[arg(long, requires = "server", value_parser = clap::value_parser!(u16).range(1..))]
    pub(crate) port: Option<u16>,

    /// 连接令牌。服务端省略时自动生成
    #[arg(long, value_name = "TOKEN")]
    pub(crate) token: Option<String>,
}
