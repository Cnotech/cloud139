mod delete;
mod directory;
mod download;
mod entry;
mod list;
mod quota;
mod search;
mod sync;
mod trash;
mod upload;

pub use quota::StorageQuota;

use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::progress::{Progress, ProgressFactory, SharedProgressFactory};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::OnceCell;

/// 客户端构造器。普通请求使用读取超时，上传分片单独按传输活动计时。
#[must_use]
pub struct Cloud139Builder {
    config: Config,
    connect: Duration,
    read: Duration,
}

impl Cloud139Builder {
    /// 设置连接超时，默认 10 秒。
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect = timeout;
        self
    }
    /// 设置两次读取之间的超时，默认 30 秒。
    pub fn read_timeout(mut self, timeout: Duration) -> Self {
        self.read = timeout;
        self
    }
    /// 校验配置并创建客户端。超时不能为零。
    pub fn build(self) -> Result<Cloud139, ClientError> {
        let config = Arc::new(PersonalConfig::new(self.config)?);
        if self.connect.is_zero() || self.read.is_zero() {
            return Err(crate::error::invalid("连接和读取超时必须大于零"));
        }
        Ok(Cloud139 {
            config,
            http: HttpClientWrapper::with_timeouts(self.connect, self.read)?,
            user_domain_id: Arc::new(OnceCell::new()),
            progress: None,
        })
    }
}

/// 账号客户端。克隆时共享已校验的配置、HTTP 连接池和进度工厂。
/// 通过 [`Cloud139::personal`] 访问个人云。
#[derive(Clone)]
pub struct Cloud139 {
    config: Arc<PersonalConfig<Config>>,
    http: HttpClientWrapper,
    user_domain_id: Arc<OnceCell<String>>,
    progress: Option<SharedProgressFactory>,
}

impl Cloud139 {
    fn config(&self) -> PersonalConfig<&Config> {
        self.config.as_ref().as_ref()
    }

    /// 返回用于展示的登录账号，隐藏大陆手机号的中间四位。不要用于身份校验。
    pub fn display_account(&self) -> Option<String> {
        let account = self.config.account.trim();
        if account.is_empty() {
            return None;
        }
        let number = account
            .strip_prefix("+86")
            .or_else(|| account.strip_prefix("86"))
            .unwrap_or(account);
        if number.len() == 11
            && number.starts_with('1')
            && number.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(format!("{}****{}", &number[..3], &number[7..]));
        }
        Some(account.to_owned())
    }

    /// 校验存储类型并创建 HTTP 客户端。调用云端操作时验证凭据。
    pub fn new(config: Config) -> Result<Self, ClientError> {
        Self::builder(config).build()
    }

    /// 自定义连接及读取超时。克隆客户端会共享配置和连接池。
    pub fn builder(config: Config) -> Cloud139Builder {
        Cloud139Builder {
            config,
            connect: Duration::from_secs(10),
            read: Duration::from_secs(30),
        }
    }

    /// 绑定按文件创建进度对象的工厂。返回 `None` 可跳过该文件的进度通知。
    ///
    /// 目录上传和递归下载按需调用工厂。传入的大小只属于当前文件，未知时为 0。
    /// 显示目录总进度时，请为同一次操作共享一份统计状态，通过
    /// [`TransferProgress::set_batch`](crate::progress::TransferProgress::set_batch)
    /// 设置总量。逐次累加工厂收到的大小会让进度在文件之间回落。
    #[must_use]
    pub fn with_progress(
        mut self,
        make: impl Fn(&str, u64) -> Option<Progress> + Send + Sync + 'static,
    ) -> Self {
        self.progress = Some(Arc::new(make));
        self
    }

    /// 借用此账号的个人云，无需重复校验配置或创建连接池。
    pub fn personal(&self) -> PersonalDrive<'_> {
        PersonalDrive { client: self }
    }

    fn progress_factory(&self) -> Option<&ProgressFactory<'_>> {
        self.progress
            .as_deref()
            .map(|make| make as &ProgressFactory<'_>)
    }
}

/// 个人云的文件、目录和同步操作。借用 [`Cloud139`]，可以直接复制。
///
/// 跨任务使用时，将账号客户端的克隆移入任务，再调用 [`Cloud139::personal`]。
#[derive(Clone, Copy)]
pub struct PersonalDrive<'a> {
    client: &'a Cloud139,
}
