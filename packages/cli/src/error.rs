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
    use cloud139::ClientError;

    let message = match error {
        ClientError::ForceRequired => "请使用 --force 参数确认继续",
        ClientError::UnsupportedDownloadDirectory => "下载目录需要显式指定 -r / --recursive",
        ClientError::RecursiveRemoveRequired => "删除目录需要显式指定 -r / --recursive",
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
        ClientError::UploadIncomplete(result)
            if result
                .failures
                .iter()
                .any(|failure| matches!(failure.error, ClientError::ForceRequired)) =>
        {
            return format!("{error}；请使用 --force 参数确认继续");
        }
        _ => return error.to_string(),
    };
    message.to_owned()
}
