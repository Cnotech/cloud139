//! 只有同步规则的本地普通文件才会产生暂缓项，目录枚举失败仍须终止扫描。
use crate::{protocol::Operation, queue::Step, store::now};
use anyhow::Result;
use cloud139::{ClientError, ClientErrorDetail, download::FileVersion, sync::LocalStamp};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) enum Delay {
    Busy,
    Changing,
    Until(i64),
}
impl Delay {
    pub(crate) fn from_error(e: &ClientError) -> Option<Self> {
        match e.detail() {
            ClientErrorDetail::FileBusy => Some(Self::Busy),
            ClientErrorDetail::FileUnstable(seconds) => {
                Some(Self::Until(now() + i64::from(*seconds)))
            }
            ClientErrorDetail::FileChanging => Some(Self::Changing),
            _ => None,
        }
    }
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Busy => "文件被占用",
            Self::Changing => "检测到写入变化",
            Self::Until(_) => "等待文件稳定",
        }
    }
    pub(crate) fn due(self, round: u32) -> i64 {
        match self {
            Self::Until(t) => t.max(now() + 1),
            _ => {
                now()
                    + match round {
                        1 => 60,
                        2 => 120,
                        3 => 300,
                        _ => return i64::MAX,
                    }
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct LocalCheck {
    pub(crate) delay: Option<Delay>,
    pub(crate) rounds: u32,
    seconds: u32,
    identity: String,
}
impl Step {
    pub(crate) fn delay(&self) -> Option<Delay> {
        self.local_check.as_ref()?.delay
    }
    pub(crate) async fn scan_file(
        &mut self,
        path: &Path,
        meta: &std::fs::Metadata,
        seconds: u32,
    ) -> Result<Option<FileVersion>> {
        let replace = matches!(self.op, Operation::Download);
        let identity = crate::queue::plan::local_version(meta)?;
        let result = async {
            let stamp = LocalStamp::inspect(path, replace, seconds)?;
            let version = stamp.version(path, replace).await?;
            if version.identity().as_str() != identity {
                return Err(ClientError::new(ClientErrorDetail::FileChanging));
            }
            Ok(version)
        }
        .await;
        let (version, delay) = match result {
            Ok(v) => (Some(v), None),
            Err(e) => match Delay::from_error(&e) {
                Some(d) => (None, Some(d)),
                None => return Err(e.into()),
            },
        };
        self.local_check = Some(LocalCheck {
            delay,
            rounds: u32::from(delay.is_some()),
            seconds,
            identity,
        });
        Ok(version)
    }

    pub(crate) async fn confirm_file(&self) -> Result<()> {
        let Some(check) = &self.local_check else {
            return Ok(());
        };
        let replace = matches!(self.op, Operation::Download);
        if replace && matches!(self.decision, crate::protocol::Decision::Rename(_)) {
            return Ok(());
        }
        let (path, digest) = if replace {
            (&self.target, &self.existing_hash)
        } else {
            (&self.source.path, &self.hash)
        };
        let path = Path::new(path);
        let stamp = LocalStamp::inspect(path, replace, check.seconds)?;
        let current = stamp.version(path, replace).await?;
        if current.identity().as_str() != check.identity
            || Some(hex::encode(current.sha256())) != *digest
        {
            return Err(ClientError::new(ClientErrorDetail::FileChanging).into());
        }
        Ok(())
    }
}
