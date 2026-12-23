use crate::cli::Commands;
use cloud139::ClientError;
use std::fmt;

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

pub(crate) fn client_error_message(error: &cloud139::ClientError) -> String {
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
        _ => return error.to_string(),
    };
    message.to_owned()
}

/// 仅携带操作对象，排除登录参数和搜索关键词。
pub(crate) fn subject(command: &Commands) -> Option<String> {
    match command {
        Commands::Upload(args) => Some(format!("本地路径 {}", args.local_path)),
        Commands::Download(args) => Some(args.remote_path.clone()),
        Commands::Ls(args) => Some(args.path.clone()),
        Commands::Search(args) => Some(args.path.clone()),
        Commands::Mkdir(args) => Some(args.path.clone()),
        Commands::Rm(args) => Some(args.path.clone()),
        Commands::Rename(args) => Some(format!("{} → {}", args.source, args.target)),
        Commands::Mv(args) => Some(format!("{} → {}", args.source.join("、"), args.target)),
        Commands::Cp(args) => Some(format!("{} → {}", args.source.join("、"), args.target)),
        Commands::Login(_) | Commands::Quota | Commands::Sync(_) => None,
    }
}

pub(crate) fn report(error: &anyhow::Error, subject: Option<&str>) {
    let Some(cause) = error.downcast_ref::<ClientError>() else {
        crate::error!("{error}");
        return;
    };
    let message = client_error_message(cause);
    match subject {
        Some(path)
            if !path.is_empty()
                && !matches!(
                    cause,
                    ClientError::Config(_)
                        | ClientError::UnsupportedStorage
                        | ClientError::UploadDirectoryNotFound { .. }
                ) =>
        {
            crate::error!("{path}  ·  {message}")
        }
        _ => crate::error!("{message}"),
    }
    let hint = match cause {
        ClientError::NotLoggedIn | ClientError::TokenExpired => {
            "运行 cloud139 login qrcode 重新登录"
        }
        ClientError::UnsupportedDownloadDirectory => "下载目录需要显式指定 -r / --recursive",
        ClientError::UploadDirectoryNotFound { .. } => {
            "请先用 cloud139 mkdir -p 创建云端目录，或指定已有目录下的文件名"
        }
        ClientError::RecursiveRemoveRequired => {
            "删除目录需要显式指定 -r / --recursive，目录及其内容将移入回收站"
        }
        ClientError::ForceRequired => "如要允许同名文件冲突，请使用 --force 参数确认继续",
        ClientError::UploadIncomplete(result)
            if result
                .failures
                .iter()
                .any(|failure| matches!(failure.error, ClientError::ForceRequired)) =>
        {
            "如要让云端为同名文件分配新名称，请使用 --force 参数确认继续"
        }
        _ => return,
    };
    crate::logger::hint(hint);
}
