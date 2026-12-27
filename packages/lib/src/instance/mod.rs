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

/// 仅用于离线测试的本地模拟服务。该服务将收到测试账号凭据。
#[cfg(feature = "test-support")]
#[derive(Clone, Debug)]
pub struct TestEndpoint(String);

#[cfg(feature = "test-support")]
impl TestEndpoint {
    /// 仅接受显式非零端口的 IPv4 回环 HTTP 地址，不允许路径或凭据。
    pub fn loopback(origin: &str) -> Result<Self, ClientError> {
        let port = origin
            .strip_prefix("http://127.0.0.1:")
            .and_then(|port| port.parse::<std::num::NonZeroU16>().ok())
            .ok_or_else(|| crate::error::invalid("模拟服务必须使用 IPv4 回环地址和非零端口"))?;
        Ok(Self(format!("http://127.0.0.1:{port}")))
    }
    pub(crate) fn origin(&self) -> &str {
        &self.0
    }
}

/// 需要路径但只提供 ID 时的反查策略。直接按 ID 访问及显式反查不受影响。
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub enum IdLookupPolicy {
    /// 在发出请求前返回 [crate::ClientErrorKind::PathRequired]。
    #[default]
    Deny,
    /// 允许按需从根目录遍历，最坏可能扫描整个云盘。
    Allow,
}

/// 客户端构造器。普通请求使用读取超时，上传分片单独按传输活动计时。
#[must_use]
pub struct Cloud139Builder {
    id_lookup_policy: IdLookupPolicy,
    config: Config,
    #[cfg(feature = "test-support")]
    endpoint: Option<TestEndpoint>,
    connect: Duration,
    read: Duration,
}

impl Cloud139Builder {
    /// 设置隐式反查策略，默认为 [IdLookupPolicy::Deny]。客户端克隆沿用相同策略。
    /// 参见 [crate::EntryRef] 对各操作请求成本的说明。
    pub fn id_lookup_policy(mut self, policy: IdLookupPolicy) -> Self {
        self.id_lookup_policy = policy;
        self
    }

    /// 只用于离线夹具。固定当前客户端的个人云、用户及搜索路由服务。
    #[cfg(feature = "test-support")]
    pub fn test_endpoint(mut self, endpoint: TestEndpoint) -> Self {
        self.config.personal_cloud_host = Some(endpoint.0.clone());
        self.endpoint = Some(endpoint);
        self
    }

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
        let mut http = HttpClientWrapper::with_timeouts(self.connect, self.read)?;
        http.id_lookup_policy = self.id_lookup_policy;
        Ok(Cloud139 {
            config,
            http,
            #[cfg(feature = "test-support")]
            endpoint: self.endpoint.map(Arc::new),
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
    pub(crate) http: HttpClientWrapper,
    #[cfg(feature = "test-support")]
    endpoint: Option<Arc<TestEndpoint>>,
    user_domain_id: Arc<OnceCell<String>>,
    progress: Option<SharedProgressFactory>,
}

impl Cloud139 {
    fn user_origin(&self) -> &str {
        #[cfg(feature = "test-support")]
        if let Some(endpoint) = &self.endpoint {
            return endpoint.origin();
        }
        crate::protocol::USER_ORIGIN
    }

    fn route_url(&self) -> std::borrow::Cow<'static, str> {
        #[cfg(feature = "test-support")]
        if let Some(endpoint) = &self.endpoint {
            return format!("{}/user/route/qryRoutePolicy", endpoint.origin()).into();
        }
        crate::protocol::ROUTE_POLICY_URL.into()
    }

    fn config(&self) -> PersonalConfig<&Config> {
        self.config.as_ref().as_ref()
    }

    /// 返回当前账号的展示名称，脱敏规则见 [Config::display_account]。
    pub fn display_account(&self) -> Option<String> {
        self.config.as_ref().as_ref().display_account()
    }

    /// 校验存储类型并创建 HTTP 客户端。调用云端操作时验证凭据。
    pub fn new(config: Config) -> Result<Self, ClientError> {
        Self::builder(config).build()
    }

    /// 自定义连接及读取超时。克隆客户端会共享配置和连接池。
    pub fn builder(config: Config) -> Cloud139Builder {
        Cloud139Builder {
            id_lookup_policy: Default::default(),
            config,
            #[cfg(feature = "test-support")]
            endpoint: None,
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
