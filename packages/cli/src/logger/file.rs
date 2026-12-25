use crate::cli::{Cli, Commands};
use crate::config::store_for_path;
use anyhow::{Context, Result, ensure};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

pub(super) fn role(cli: &Cli) -> &'static str {
    match &cli.command {
        Commands::Interactive(args) if args.server => "server",
        Commands::Interactive(_) => "client",
        command => command.name(),
    }
}

pub(super) fn open(cli: &Cli) -> Result<Option<(PathBuf, File)>> {
    match cli.log_file.as_deref() {
        Some(path)
            if path.is_dir() || path.to_string_lossy().ends_with(std::path::is_separator) =>
        {
            in_directory(path, cli).map(Some)
        }
        Some(path) => Ok(Some((path.to_owned(), create(path, cli, false)?))),
        // 默认日志不能阻止正常命令，例如上传当前目录或在只读目录中运行。
        None if cfg!(debug_assertions) => Ok(in_directory(Path::new("logs"), cli).ok()),
        None => Ok(None),
    }
}

fn in_directory(dir: &Path, cli: &Cli) -> Result<(PathBuf, File)> {
    let timestamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ").to_string();
    let stem = format!("cloud139-{timestamp}-{}-{}", role(cli), std::process::id());
    let mut path = dir.join(format!("{stem}.log"));
    for n in 1..=100 {
        match create(&path, cli, true) {
            Ok(file) => return Ok((path, file)),
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
                    && path.exists() =>
            {
                path = dir.join(format!("{stem}-{n}.log"));
            }
            Err(error) => return Err(error),
        }
    }
    anyhow::bail!("无法为日志分配新文件名")
}

fn create(path: &Path, cli: &Cli, create_dir: bool) -> Result<File> {
    let log_path = resolve_path(path)?;
    let protected = protected_paths(cli);
    for (path, include_children, label) in &protected {
        // 不能把尚不存在的配置、输入文件或输出文件建成日志目录。
        let block_children = *include_children || !path.exists();
        let path = resolve_path(path)?;
        ensure!(
            !path.starts_with(&log_path) && !(block_children && log_path.starts_with(&path)),
            "日志文件路径与{label}冲突"
        );
    }
    if create_dir {
        let dir = path.parent().context("缺少日志目录")?;
        fs::create_dir_all(dir)
            .with_context(|| format!("无法创建日志目录 {}", cloud139::display_native_path(dir)))?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(path)
        .with_context(|| format!("无法新建日志文件 {}", cloud139::display_native_path(path)))?;

    // 新建前无法仅凭路径确定文件系统是否将不同拼写解析为同一名称。
    for (protected, include_children, label) in protected {
        if protected
            .ancestors()
            .any(|candidate| same_file(path, candidate))
            || (include_children
                && log_path
                    .ancestors()
                    .skip(1)
                    .any(|parent| same_file(parent, &protected)))
        {
            drop(file);
            fs::remove_file(path).context("无法清除发生路径冲突的空日志文件")?;
            anyhow::bail!("日志文件路径与{label}冲突");
        }
    }
    Ok(file)
}

#[cfg(unix)]
fn same_file(left: &Path, right: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(left), fs::metadata(right)) {
        (Ok(left), Ok(right)) => (left.dev(), left.ino()) == (right.dev(), right.ino()),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn protected_paths(cli: &Cli) -> Vec<(PathBuf, bool, &'static str)> {
    let mut paths: Vec<_> =
        if matches!(&cli.command, Commands::Interactive(args) if args.connect.is_some()) {
            Vec::new()
        } else {
            store_for_path(cli.config.as_deref()).candidates().to_vec()
        }
        .into_iter()
        .map(|path| (path, false, "配置文件"))
        .collect();
    match &cli.command {
        Commands::Ls(args) => {
            if let Some(output) = &args.output {
                paths.push((PathBuf::from(output), false, "列表输出文件"));
            }
        }
        Commands::Search(args) => {
            if let Some(output) = &args.output {
                paths.push((output.clone(), false, "搜索输出文件"));
            }
        }
        Commands::Upload(args) => {
            let source = Path::new(&args.local_path);
            paths.push((source.to_owned(), source.is_dir(), "上传源"));
        }
        Commands::Download(args) if !args.get_url => {
            if let Ok(path) = args.download_options().destination(&args.remote_path) {
                let include_children = args.recursive || path.is_dir();
                paths.push((path, include_children, "下载目标"));
            }
        }
        Commands::Sync(args) => {
            if !args.src.starts_with("cloud:") {
                let source = Path::new(&args.src);
                paths.push((source.to_owned(), source.is_dir(), "同步源"));
            }
            if !args.dest.starts_with("cloud:") {
                paths.push((PathBuf::from(&args.dest), true, "同步目标"));
            }
        }
        _ => {}
    }

    paths
}

fn resolve_path(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    if let Ok(resolved) = fs::canonicalize(&absolute) {
        return Ok(resolved);
    }
    // 目标可以尚不存在，先解析已存在的祖先路径。
    for ancestor in absolute.ancestors().skip(1) {
        if let Ok(resolved) = fs::canonicalize(ancestor) {
            return Ok(resolved.join(absolute.strip_prefix(ancestor)?));
        }
    }
    Ok(absolute)
}
