use cloud139::ClientError;
use thiserror::Error;

/// 带自定义退出码的命令错误。
#[derive(Debug, Error)]
#[error("{message}")]
pub(crate) struct CommandExit {
    code: i32,
    message: Box<str>,
    pub(crate) hint: Option<&'static str>,
    #[source]
    source: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl CommandExit {
    pub(crate) fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into().into_boxed_str(),
            hint: None,
            source: None,
        }
    }

    pub(crate) fn with_hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub(crate) fn invalid_arguments(error: ClientError) -> Self {
        let message = match error.detail() {
            cloud139::ClientErrorDetail::Other(message) => message.clone(),
            _ => error.to_string(),
        };
        Self::invalid_arguments_with_message(error, message)
    }

    pub(crate) fn invalid_arguments_with_message(
        error: ClientError,
        message: impl Into<String>,
    ) -> Self {
        Self {
            source: Some(error.into()),
            ..Self::new(2, message)
        }
    }

    pub(crate) fn code(&self) -> i32 {
        self.code
    }
}

/// 只在操作失败时补充诊断所需的路径，不保存登录凭据或搜索关键词。
#[derive(Debug, Error)]
#[error("{subject}")]
pub(crate) struct CommandContext {
    pub(crate) subject: String,
    hint: fn(&ClientError) -> Option<&'static str>,
}

impl CommandContext {
    pub(crate) fn new(subject: String) -> Self {
        Self {
            subject,
            hint: |_| None,
        }
    }

    pub(crate) fn hint(&self, cause: &ClientError) -> Option<&'static str> {
        (self.hint)(cause)
    }

    pub(crate) fn with_hint(mut self, hint: fn(&ClientError) -> Option<&'static str>) -> Self {
        self.hint = hint;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_arguments_preserve_client_error_and_exit_code() {
        let error = anyhow::Error::new(CommandExit::invalid_arguments(ClientError::new(
            cloud139::ClientErrorDetail::InvalidPagination,
        )));
        assert_eq!(error.downcast_ref::<CommandExit>().unwrap().code(), 2);
        assert_eq!(error.to_string(), "页码和每页数量必须大于 0");
        assert!(matches!(
            error.root_cause().downcast_ref::<ClientError>(),
            Some(ClientError {
                detail: cloud139::ClientErrorDetail::InvalidPagination,
                ..
            })
        ));
    }
}
