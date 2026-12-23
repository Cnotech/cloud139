use crate::cli::{Cli, Commands};
use crate::config::error::ConfigWriteError;
use cloud139::{ClientError, ConfigError};
use std::fmt;
use std::io;
use std::path::PathBuf;

/// 带自定义退出码的命令错误。
#[derive(Debug)]
pub(crate) struct CommandExit {
    code: i32,
    message: String,
}

impl CommandExit {
    pub(crate) fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn code(&self) -> i32 {
        self.code
    }
}

impl fmt::Display for CommandExit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for CommandExit {}

pub(crate) fn client_error_message(error: &ClientError) -> String {
    let message = match error {
        ClientError::InvalidSyncEndpoints {
            both_remote: false, ..
        } => "SRC 和 DEST 都是本地路径，请使用 cp/mv 或系统工具",
        ClientError::InvalidSyncEndpoints {
            both_remote: true, ..
        } => "SRC 和 DEST 都是云端路径，请使用 cp/mv 命令",
        ClientError::VerifyRequiresUpload => "--verify 要求目标路径以 cloud: 开头",
        ClientError::VerifyRequiresSerial => "--verify 只允许 -j 1",
        ClientError::VerifyDeleteRequiresSourceFile => {
            "--verify --delete 要求同步范围内至少有一个源文件"
        }
        ClientError::DeleteRequiresDirectory => "单文件同步不支持 --delete",
        ClientError::Other(message) => message,
        ClientError::UnsupportedStorage => "当前仅支持个人云，请检查配置中的 storage_type",
        ClientError::Io(error) => return io_reason(error),
        ClientError::Api(error) | ClientError::ApiTransient(error) => return error.to_string(),
        ClientError::UploadDirectoryNotFound { path, .. } => {
            return format!("远程目标目录 {path} 不存在");
        }
        ClientError::Context {
            message, source, ..
        } => {
            return match source.as_ref() {
                ClientError::FileNotFound => format!("{message} 不存在"),
                ClientError::Io(error) if error.kind() == io::ErrorKind::NotFound => {
                    format!("{message} 不存在")
                }
                ClientError::ForceRequired => format!("{message} 已存在"),
                _ => format!("{message}  ·  {}", client_error_message(source)),
            };
        }
        ClientError::UploadIncomplete(result) => {
            return format!(
                "目录上传未完成，成功 {} 个，失败 {} 个",
                result.uploaded,
                result.failures.len()
            );
        }
        ClientError::Operation(source) => {
            if let Some(io) = source.downcast_ref::<io::Error>() {
                return io_reason(io);
            }
            return source.to_string();
        }
        _ => return error.to_string(),
    };
    message.to_owned()
}

pub(crate) fn io_reason(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "路径不存在",
        io::ErrorKind::PermissionDenied => "权限不足",
        io::ErrorKind::AlreadyExists => "已存在同名文件或目录",
        io::ErrorKind::NotADirectory => "父路径不是目录",
        io::ErrorKind::IsADirectory => "该路径是目录，需要指定文件名",
        io::ErrorKind::StorageFull => "磁盘空间不足",
        io::ErrorKind::ReadOnlyFilesystem => "文件系统只读",
        io::ErrorKind::TimedOut => "操作超时",
        _ => return error.to_string(),
    }
    .to_owned()
}

/// 在命令被消费前只保留诊断所需的路径，不复制登录凭据或搜索关键词。
pub(crate) struct Diagnostics {
    subject: Option<String>,
    command: &'static str,
    config: Option<PathBuf>,
}

impl Diagnostics {
    pub(crate) fn new(cli: &Cli) -> Self {
        let subject = match &cli.command {
            Commands::Upload(args) => Some(format!("本地源路径 {}", args.local_path)),
            Commands::Download(args) => Some(format!("远程源路径 {}", args.remote_path)),
            Commands::Ls(args) => Some(format!("远程目录 {}", args.path)),
            Commands::Search(args) => Some(format!("远程搜索目录 {}", args.path)),
            Commands::Mkdir(args) => Some(format!("远程目录 {}", args.path)),
            Commands::Rm(args) => Some(format!("远程路径 {}", args.path)),
            Commands::Rename(args) => Some(format!("远程源路径 {}", args.source)),
            Commands::Mv(args) => Some(format!("{} → {}", args.source.join("、"), args.target)),
            Commands::Cp(args) => Some(format!("{} → {}", args.source.join("、"), args.target)),
            Commands::Login(_) | Commands::Quota | Commands::Sync(_) => None,
        };
        Self {
            subject,
            command: cli.command.name(),
            config: cli.config.clone(),
        }
    }

    pub(crate) fn report(&self, error: &anyhow::Error) {
        if let Some(cause) = error.downcast_ref::<ClientError>() {
            crate::error!("{}", self.message(cause));
            if let ClientError::UploadIncomplete(result) = cause {
                self.upload_failures(result);
            } else if let Some(hint) = self.hint(cause) {
                crate::logger::hint(hint);
            }
        } else if let Some(ConfigWriteError::File(cause)) = error.downcast_ref::<ConfigWriteError>()
        {
            crate::error!(
                "无法保存登录配置{}  ·  {}",
                self.config_path(),
                config_reason(cause)
            );
        } else if let Some(io) = error.downcast_ref::<io::Error>() {
            // 导出和日志写入的上下文提供具体文件名。
            if error.chain().nth(1).is_some() {
                crate::error!("{error}  ·  {}", io_reason(io));
            } else {
                crate::error!("{}", io_reason(io));
            }
        } else {
            crate::error!("{error}");
        }
    }

    fn upload_failures(&self, result: &cloud139::UploadIncomplete) {
        let mut hints = result
            .failures
            .iter()
            .map(|failure| self.hint(&failure.error));
        let common = hints
            .next()
            .flatten()
            .filter(|first| hints.all(|hint| hint == Some(*first)));
        for failure in &result.failures {
            crate::error!(
                "上传 {} 失败  ·  {}",
                failure.path,
                client_error_message(&failure.error)
            );
            if common.is_none()
                && let Some(hint) = self.hint(&failure.error)
            {
                crate::logger::hint(hint);
            }
        }
        if let Some(hint) = common {
            crate::logger::hint(hint);
        }
    }

    fn config_path(&self) -> String {
        self.config
            .as_ref()
            .map(|path| format!(" {}", path.display()))
            .unwrap_or_default()
    }

    fn message(&self, error: &ClientError) -> String {
        match error {
            ClientError::Config(ConfigError::NotFound) => {
                return format!("未找到登录配置{}", self.config_path());
            }
            ClientError::Config(cause) => {
                return format!(
                    "无法读取登录配置{}  ·  {}",
                    self.config_path(),
                    config_reason(cause)
                );
            }
            ClientError::NotLoggedIn
            | ClientError::TokenExpired
            | ClientError::UnsupportedStorage
            | ClientError::RemoteNotDirectory { .. }
            | ClientError::DirectoryConflict { .. }
            | ClientError::DirectoryExists { .. }
            | ClientError::Context { .. }
            | ClientError::UploadDirectoryNotFound { .. }
            | ClientError::Other(_) => return client_error_message(error),
            _ => {}
        }
        match &self.subject {
            Some(path) if matches!(error, ClientError::FileNotFound) => format!("{path} 不存在"),
            Some(path) => format!("{path}  ·  {}", client_error_message(error)),
            None => client_error_message(error),
        }
    }

    fn hint(&self, error: &ClientError) -> Option<&'static str> {
        let cause = match error {
            ClientError::Context { source, .. } => source.as_ref(),
            _ => error,
        };
        Some(match cause {
            ClientError::Config(ConfigError::NotFound)
            | ClientError::NotLoggedIn
            | ClientError::TokenExpired => {
                if self.config.is_some() {
                    "请检查 --config 路径，或使用相同的 --config 参数运行 cloud139 login qrcode"
                } else {
                    "运行 cloud139 login qrcode 登录"
                }
            }
            ClientError::FileNotFound if self.command == "mkdir" => "使用 -p 自动创建缺失的父目录",
            ClientError::DirectoryExists { .. } => "使用 -p 可保留已有目录并成功返回",
            ClientError::UnsupportedDownloadDirectory => "下载目录需要显式指定 -r / --recursive",
            ClientError::RecursiveRemoveRequired => {
                "删除目录需要显式指定 -r / --recursive，目录及其内容将移入回收站"
            }
            ClientError::UploadDirectoryNotFound { .. } => {
                "请先用 cloud139 mkdir -p 创建远程目录，或指定已有目录下的文件名"
            }
            ClientError::DirectoryConflict { .. } if self.command == "rename" => {
                "涉及目录的同名冲突不能强制处理，请使用其他名称"
            }
            ClientError::DirectoryConflict { .. } => {
                "涉及目录的同名冲突不能强制处理，请更换目标目录或重命名源条目"
            }
            ClientError::ForceRequired if self.command == "upload" => {
                "如需由云端为同名新文件分配名称，请使用 --force 参数确认继续"
            }
            ClientError::ForceRequired => "如要允许同名文件冲突，请使用 --force 参数确认继续",
            _ => return None,
        })
    }
}

fn config_reason(error: &ConfigError) -> String {
    match error {
        ConfigError::Io(io) => io_reason(io),
        ConfigError::TomlDe(reason) => reason.to_string(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn search_reports_only_the_remote_directory() {
        let cli = Cli::parse_from(["cloud139", "search", "private-keyword", "/docs"]);
        let diagnostics = Diagnostics::new(&cli);
        assert_eq!(
            diagnostics.message(&ClientError::FileNotFound),
            "远程搜索目录 /docs 不存在"
        );
    }
}
