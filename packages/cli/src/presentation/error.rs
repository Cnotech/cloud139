//! 将命令错误转换为终端诊断，保留原始错误链供入口判断退出状态。
use super::output::upload;
use crate::error::{CommandContext, CommandExit};
use cloud139::{ClientError, ConfigError};
use std::io;
use std::path::Path;

pub(crate) fn report(error: &anyhow::Error, config: Option<&Path>) {
    let diagnostics = Diagnostics {
        context: error.downcast_ref(),
        config,
    };
    if let Some(cause) = error.downcast_ref::<ClientError>() {
        if let Some(reason) = cloud139::share::ShareError::from_error(cause) {
            crate::error!("{}  ·  {}", reason.code(), cause);
            return;
        }
        if let cloud139::ClientErrorDetail::UploadIncomplete(result) = cause.detail() {
            return upload::report_failures(result, &diagnostics);
        }
        crate::error!("{}", diagnostics.message(cause, diagnostics.subject()));
        if let Some(hint) = diagnostics.hint(cause) {
            crate::logger::hint(hint);
        }
    } else if let Some(cause) = error.downcast_ref::<ConfigError>() {
        crate::error!(
            "无法保存登录配置{}  ·  {}",
            diagnostics.config_path(),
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
        if let Some(hint) = error
            .downcast_ref::<CommandExit>()
            .and_then(|exit| exit.hint)
        {
            crate::logger::hint(hint);
        }
    }
    if error.is::<cloud139_interactive::TaskDatabaseError>() {
        crate::logger::hint("尝试运行 cloud139 clean 删除损坏的数据库");
    } else if error.is::<cloud139_interactive::ServerStartupError>() {
        crate::logger::hint(if config.is_some() {
            "请稍后重试。若仍失败，使用相同的 --config 参数运行 cloud139 interactive --server 查看原因"
        } else {
            "请稍后重试。若仍失败，运行 cloud139 interactive --server 查看原因"
        });
    }
}

pub(super) struct Diagnostics<'a> {
    context: Option<&'a CommandContext>,
    config: Option<&'a Path>,
}

impl Diagnostics<'_> {
    pub(super) fn subject(&self) -> Option<&str> {
        self.context.map(|context| context.subject.as_str())
    }

    fn config_path(&self) -> String {
        self.config
            .map(|path| format!(" {}", cloud139::display_native_path(path)))
            .unwrap_or_default()
    }

    pub(super) fn message(&self, error: &ClientError, subject: Option<&str>) -> String {
        // 自带路径或上下文的错误直接展示，避免把命令的源路径误标为失败对象。
        let context = error.contexts().collect::<Vec<_>>().join("  ·  ");
        if !context.is_empty() && error.is_not_found() {
            return format!("{context} 不存在");
        }
        let subject = if context.is_empty() {
            subject
        } else {
            Some(context.as_str())
        };
        let reason = match error.detail() {
            cloud139::ClientErrorDetail::Config(ConfigError::NotFound) => {
                return format!("未找到登录配置{}", self.config_path());
            }
            cloud139::ClientErrorDetail::Config(cause) => {
                return format!(
                    "无法读取登录配置{}  ·  {}",
                    self.config_path(),
                    config_reason(cause)
                );
            }
            cloud139::ClientErrorDetail::NotLoggedIn
            | cloud139::ClientErrorDetail::TokenExpired
            | cloud139::ClientErrorDetail::RemoteNotDirectory { .. }
            | cloud139::ClientErrorDetail::DirectoryConflict { .. }
            | cloud139::ClientErrorDetail::DirectoryExists { .. } => {
                return error.to_string();
            }
            cloud139::ClientErrorDetail::UnsupportedStorage => {
                return "当前仅支持个人云，请检查配置中的 storage_type".to_owned();
            }
            cloud139::ClientErrorDetail::Other(message)
            | cloud139::ClientErrorDetail::InvalidInput(message) => {
                return with_subject(subject, message.clone());
            }
            cloud139::ClientErrorDetail::UploadDirectoryNotFound { path, .. } => {
                return format!("远程目标目录 {path} 不存在");
            }
            cloud139::ClientErrorDetail::FileConflict { path, .. } => {
                return format!("远程目标文件 {path} 已存在");
            }
            cloud139::ClientErrorDetail::FileNotFound => {
                return match subject {
                    Some(path) => format!("{path} 不存在"),
                    None => error.to_string(),
                };
            }
            cloud139::ClientErrorDetail::Io(error) => io_reason(error),
            cloud139::ClientErrorDetail::Api(error)
            | cloud139::ClientErrorDetail::ApiTransient(error) => error.to_string(),
            cloud139::ClientErrorDetail::Operation(source) => source
                .downcast_ref::<io::Error>()
                .map_or_else(|| source.to_string(), io_reason),
            _ => error.to_string(),
        };
        with_subject(subject, reason)
    }

    pub(super) fn hint(&self, error: &ClientError) -> Option<&'static str> {
        let cause = error;
        if let Some(hint) = self.context.and_then(|context| context.hint(cause)) {
            return Some(hint);
        }
        Some(match cause.detail() {
            cloud139::ClientErrorDetail::Config(ConfigError::NotFound)
            | cloud139::ClientErrorDetail::NotLoggedIn
            | cloud139::ClientErrorDetail::TokenExpired => {
                if self.config.is_some() {
                    "请检查 --config 路径，或使用相同的 --config 参数运行 cloud139 login qrcode"
                } else {
                    "运行 cloud139 login qrcode 登录"
                }
            }
            cloud139::ClientErrorDetail::Config(cause)
                if cloud139_interactive::clean::can_recover_config(
                    &crate::config::store_for_path(self.config),
                    cause,
                ) =>
            {
                "尝试运行 cloud139 clean，仅删除损坏的配置文件后重新登录"
            }
            cloud139::ClientErrorDetail::DirectoryConflict { .. } => {
                "涉及目录的同名冲突不能强制处理，请更换目标目录或重命名源条目"
            }
            cloud139::ClientErrorDetail::FileConflict { .. } => {
                "如要允许同名文件冲突，请使用 --force 参数确认继续"
            }
            _ => return None,
        })
    }
}

pub(super) fn with_subject(subject: Option<&str>, reason: String) -> String {
    match subject {
        Some(path) => format!("{path}  ·  {reason}"),
        None => reason,
    }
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

fn config_reason(error: &ConfigError) -> String {
    match error {
        ConfigError::Io(io)
            if io
                .get_ref()
                .is_some_and(|cause| cause.is::<std::str::Utf8Error>()) =>
        {
            "配置文件不是有效的 UTF-8 文本".to_owned()
        }
        ConfigError::Io(io) => io_reason(io),
        ConfigError::TomlDe(reason) => reason.to_string(),
        _ => error.to_string(),
    }
}
