#[cfg(test)]
pub(crate) use super::tests::mock_origin_for_test as mock;
use crate::{
    protocol::{Account, Event, LoginToken, ReloginStatus},
    queue::Queue,
};
#[cfg(all(not(test), feature = "offline-tui"))]
use anyhow::Context;
use anyhow::{Result, ensure};
use cloud139::{Cloud139, Config, ConfigError, ConfigStore, auth::QrLogin};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{mpsc, watch};

// 每份已核验的身份独立共享在途查询，账号切换时随身份一起丢弃。
#[derive(Clone, Default)]
pub(super) struct QuotaCache(std::sync::Arc<tokio::sync::Mutex<Option<CachedQuota>>>);

struct CachedQuota {
    account: String,
    at: tokio::time::Instant,
    changes: (u64, u64),
    value: cloud139::StorageQuota,
}

impl QuotaCache {
    pub(super) async fn read(
        &self,
        queue: &Queue,
        account: &str,
        cloud: &Cloud139,
    ) -> Result<cloud139::StorageQuota> {
        use rusqlite::OptionalExtension;
        let mut slot = self.0.lock().await;
        let changes = queue.store.read(|db| {
            Ok(db
                .query_row(
                    "SELECT files,trash FROM changes WHERE account=?1",
                    [account],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .unwrap_or_default())
        })?;
        if let Some(cached) = &*slot
            && cached.account == account
            && cached.changes == changes
            && cached.at.elapsed() < Duration::from_secs(2)
        {
            return Ok(cached.value);
        }
        let value = cloud.quota().await?;
        *slot = Some(CachedQuota {
            account: account.into(),
            at: tokio::time::Instant::now(),
            changes,
            value,
        });
        Ok(value)
    }
}

#[derive(Clone)]
pub(super) struct Identity {
    pub epoch: u64,
    pub status: Account,
    pub key: String,
    pub cloud: Option<Cloud139>,
    pub quota: QuotaCache,
}

impl Identity {
    fn empty(status: Account) -> Self {
        Self {
            epoch: 0,
            status,
            key: String::new(),
            cloud: None,
            quota: Default::default(),
        }
    }
}

// 生产构建不读取测试环境变量。离线构建缺少回环端点时拒绝启动。
#[cfg(all(not(test), feature = "offline-tui"))]
pub(crate) fn mock() -> Result<String> {
    let origin = std::env::var("CLOUD139_TUI_MOCK").context("缺少离线模拟服务地址")?;
    ensure!(
        origin
            .strip_prefix("http://127.0.0.1:")
            .and_then(|s| s.parse::<u16>().ok())
            .is_some_and(|p| p != 0),
        "模拟服务必须使用 IPv4 回环地址"
    );
    Ok(origin)
}

async fn verify(config: Config) -> Result<Identity> {
    #[cfg(any(test, feature = "offline-tui"))]
    ensure!(
        config.personal_cloud_host.as_deref() == Some(mock()?.as_str()),
        "离线构建拒绝外部地址"
    );
    let builder = Cloud139::builder(config.clone());
    #[cfg(any(test, feature = "offline-tui"))]
    let builder = builder.test_endpoint(cloud139::TestEndpoint::loopback(&mock()?)?);
    let cloud = builder.build()?;
    let domain = cloud.account_domain().await?;
    // 使用认证服务返回的域和已校验凭据中的账号共同分区，绝不以配置中的显示名称恢复。
    let user = cloud139::auth::parse_login_token(&config.authorization)?;
    ensure!(
        !user.account.is_empty() && user.account == config.account,
        "凭据与配置账号不一致"
    );
    let mut hash = Sha256::new();
    hash.update(domain.as_bytes());
    hash.update([0]);
    hash.update(user.account.as_bytes());
    Ok(Identity {
        epoch: 0,
        status: Account::Ready,
        key: hex::encode(hash.finalize()),
        cloud: Some(cloud),
        quota: Default::default(),
    })
}

async fn refresh(store: &ConfigStore) -> Result<Config> {
    #[cfg(any(test, feature = "offline-tui"))]
    {
        let endpoint = format!("{}/tellin/authTokenRefresh.do", mock()?);
        let options = cloud139::auth::RefreshOptions::default().with_endpoint(&endpoint);
        Ok(store.refresh_if_due_with_options(options).await?)
    }
    #[cfg(not(any(test, feature = "offline-tui")))]
    {
        Ok(store.refresh_if_due().await?)
    }
}

pub(super) async fn monitor(path: PathBuf, queue: Queue, tx: watch::Sender<Identity>) {
    let store = ConfigStore::new(&path);
    let mut last = None;
    let mut checked = tokio::time::Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        // 唤醒后仍经过配置与账号校验。合并同一批完成事件，定时器负责兜底与到期重查。
        tokio::select! {
            _ = tick.tick() => {},
            _ = queue.wake.notified() => tokio::time::sleep(Duration::from_millis(15)).await,
        }
        let invalid = || {
            Identity::empty(Account::Invalid(format!(
                "请修复服务主机配置 {} 后重试",
                cloud139::display_native_path(&path)
            )))
        };
        let loaded = store.load();
        if !matches!(&loaded, Ok(config) if config.require_personal().is_ok()) {
            last = None;
        }
        let next = match loaded {
            Err(ConfigError::NotFound) => Some(Identity::empty(Account::Missing)),
            Err(_) => Some(invalid()),
            Ok(config) if config.require_personal().is_err() => Some(invalid()),
            Ok(config) => {
                let fingerprint = Sha256::digest(serde_json::to_vec(&config).unwrap_or_default());
                let changed = last.as_ref() != Some(&fingerprint);
                if changed
                    || checked.elapsed()
                        >= Duration::from_secs(if tx.borrow().cloud.is_some() { 300 } else { 15 })
                {
                    if changed {
                        queue.suspend();
                        if tx.borrow().cloud.is_some() {
                            let mut waiting = initial();
                            waiting.epoch = tx.borrow().epoch + 1;
                            tx.send_replace(waiting);
                        }
                    }
                    checked = tokio::time::Instant::now();
                    last = Some(fingerprint);
                    let result = async {
                        #[cfg(any(test, feature = "offline-tui"))]
                        ensure!(
                            config.personal_cloud_host.as_deref() == Some(mock()?.as_str()),
                            "离线构建拒绝外部配置"
                        );
                        let config =
                            if config.is_token_refresh_due() && config.refresh_token.is_some() {
                                refresh(&store).await?
                            } else {
                                config
                            };
                        let verified = verify(config.clone()).await?;
                        ensure!(
                            serde_json::to_vec(&store.load()?)? == serde_json::to_vec(&config)?,
                            "配置已变化"
                        );
                        Ok::<_, anyhow::Error>(verified)
                    }
                    .await;
                    Some(match result {
                        Ok(user) => user,
                        Err(error)
                            if error
                                .downcast_ref::<cloud139::ClientError>()
                                .is_some_and(|e| e.is_transient() || e.is_timeout()) =>
                        {
                            Identity::empty(Account::Invalid("网络暂不可用，等待重试".into()))
                        }
                        Err(_) => Identity::empty(Account::Expired),
                    })
                } else {
                    None
                }
            }
        };
        if let Some(mut next) = next {
            let prev = tx.borrow().clone();
            let changed = next.key != prev.key || next.status != prev.status;
            next.epoch = prev.epoch + u64::from(changed);
            if changed {
                queue.suspend();
            }
            if changed || next.cloud.is_some() {
                tx.send_replace(next);
            }
        }
        let current = tx.borrow().clone();
        if let Some(cloud) = current.cloud
            && queue.tick(&current.key, cloud).await.is_err()
        {
            queue.suspend();
            let mut failed = Identity::empty(Account::Invalid(
                "调度失败，请检查状态目录和可用空间".into(),
            ));
            failed.epoch = current.epoch + 1;
            tx.send_replace(failed);
        }
    }
}

pub(super) async fn login(
    path: &Path,
    events: mpsc::Sender<Event>,
    id: Option<u64>,
    token: Option<LoginToken>,
    progress_events: bool,
    missing: bool,
) -> Result<ConfigStoreLogin> {
    let store = ConfigStore::new(path);
    let previous = match store.load_snapshot() {
        Ok(config) if !missing => {
            config.config.require_personal()?;
            Some(config)
        }
        Ok(_) => anyhow::bail!("配置已变化，请重试"),
        Err(ConfigError::NotFound) if missing => None,
        Err(e) => return Err(e.into()),
    };
    let mut config = if let Some(token) = token {
        #[cfg(not(any(test, feature = "offline-tui")))]
        let config = cloud139::auth::login(&token.0).await?;
        #[cfg(any(test, feature = "offline-tui"))]
        let config = {
            let mut config = cloud139::auth::parse_login_token(&token.0)?;
            config.personal_cloud_host = Some(mock()?);
            Cloud139::new(config.clone())?
                .personal()
                .list_pages("/")
                .await?
                .next_page()
                .await?;
            config
        };
        config
    } else {
        scan(events, id, progress_events).await?
    };
    config.require_personal()?;
    if let Some(old) = &previous {
        config.custom_upload_part_size = old.config.custom_upload_part_size;
    }
    verify(config.clone()).await?;
    let changed = match &previous {
        Some(old) => serde_json::to_vec(&old.config)? != serde_json::to_vec(&config)?,
        None => true,
    };
    Ok(ConfigStoreLogin(store, config, changed, previous))
}

async fn scan(
    events: mpsc::Sender<Event>,
    id: Option<u64>,
    progress_events: bool,
) -> Result<Config> {
    #[cfg(any(test, feature = "offline-tui"))]
    let qr = QrLogin::start_for_test(cloud139::TestEndpoint::loopback(&mock()?)?).await?;
    #[cfg(not(any(test, feature = "offline-tui")))]
    let qr = QrLogin::start().await?;
    let url = qr.url();
    events
        .send(match id {
            Some(id) => Event::Relogin {
                id,
                status: ReloginStatus::Qr(url.clone()),
            },
            None => Event::Login {
                url: Some(url.clone()),
                message: "请用中国移动云盘扫码登录".into(),
            },
        })
        .await?;
    let config = qr
        .wait_with_confirmation(
            || {
                let _ = events.try_send(match id {
                    Some(id) => Event::Relogin {
                        id,
                        status: ReloginStatus::Scanned,
                    },
                    None => Event::Login {
                        url: Some(url),
                        message: "已扫码，请在手机上确认".into(),
                    },
                });
            },
            || {
                if let Some(id) = id.filter(|_| progress_events) {
                    let _ = events.try_send(Event::Relogin {
                        id,
                        status: ReloginStatus::Verifying,
                    });
                }
            },
        )
        .await?;
    Ok(config)
}

pub(super) struct ConfigStoreLogin(ConfigStore, Config, bool, Option<cloud139::ConfigSnapshot>);
impl ConfigStoreLogin {
    pub fn save(self) -> Result<bool> {
        if let Some(mut previous) = self.3 {
            previous.config = self.1;
            self.0.save_if_unchanged(&previous)?;
        } else {
            self.0.create(&self.1)?;
        }
        Ok(self.2)
    }
}

pub(super) fn initial() -> Identity {
    Identity::empty(Account::Invalid(crate::protocol::VERIFYING_ACCOUNT.into()))
}
