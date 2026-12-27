use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target};
use crate::services::{
    conflict::ConflictPolicy,
    mkdir::{self, MkdirMode},
    rename,
    transfer::{TransferKind, transfer},
};

impl PersonalDrive<'_> {
    /// 创建单级云端目录。父目录须已存在，目标目录须尚未创建。
    pub async fn mkdir(self, path: &str) -> Result<(), ClientError> {
        mkdir::mkdir(
            self.client.config(),
            &self.client.http,
            path,
            MkdirMode::Single,
        )
        .await
        .map(|_| ())
    }

    /// 创建云端目录及缺失的父目录，返回本次是否创建了目标目录。
    /// 目标目录已存在时返回 `false`，包括根目录。路径中遇到同名文件时返回错误。
    pub async fn mkdir_all(self, path: &str) -> Result<bool, ClientError> {
        mkdir::mkdir(
            self.client.config(),
            &self.client.http,
            path,
            MkdirMode::Parents,
        )
        .await
    }

    /// 批量复制并等待全部条目完成。遇到同名条目时返回错误。
    ///
    /// # 条目定位
    /// 推荐源、目标都带路径和 ID。仅给 ID 时按层批量查询，再复核路径与身份。详见 [crate::EntryRef]。
    pub async fn cp<'r>(
        self,
        sources: &[EntryRef<'_>],
        target: impl Into<EntryRef<'r>> + Send,
    ) -> Result<(), ClientError> {
        self.cp_with_options(sources, target, ConflictPolicy::Reject)
            .await
    }

    /// 批量复制并等待云端确认全部条目成功。部分成功也会返回错误。
    /// 等待最多 120 秒。超时后任务可能仍在执行，请先核对云端状态再决定是否重试。
    ///
    /// # 条目定位
    /// 推荐源、目标都带路径和 ID。仅给 ID 时按层批量查询，再复核路径与身份。详见 [crate::EntryRef]。
    pub async fn cp_with_options<'r>(
        self,
        sources: &[EntryRef<'_>],
        target: impl Into<EntryRef<'r>> + Send,
        policy: ConflictPolicy,
    ) -> Result<(), ClientError> {
        transfer(
            self.client.config(),
            &self.client.http,
            sources,
            target.into(),
            policy,
            TransferKind::Copy,
        )
        .await
    }

    /// 批量移动并等待全部条目完成。遇到同名条目时返回错误。
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// use cloud139::{ConflictPolicy, EntryRef};
    /// cloud.mv(&["/a.txt".into(), EntryRef::Located {path:"/b.txt",id:"file-id"}], "/archive").await?;
    /// cloud.cp_with_options(&["/archive/b.txt".into()], "/backup", ConflictPolicy::AllowFileConflict).await?;
    /// # Ok(()) }
    /// ```
    ///
    /// # 条目定位
    /// 推荐源、目标都带路径和 ID。仅给 ID 时按层批量查询，再复核路径与身份。详见 [crate::EntryRef]。
    pub async fn mv<'r>(
        self,
        sources: &[EntryRef<'_>],
        target: impl Into<EntryRef<'r>> + Send,
    ) -> Result<(), ClientError> {
        self.mv_with_options(sources, target, ConflictPolicy::Reject)
            .await
    }

    /// 批量移动并等待云端确认全部条目成功。部分成功也会返回错误。
    /// 等待最多 120 秒。超时后任务可能仍在执行，请先核对云端状态再决定是否重试。
    ///
    /// # 条目定位
    /// 推荐源、目标都带路径和 ID。仅给 ID 时按层批量查询，再复核路径与身份。详见 [crate::EntryRef]。
    pub async fn mv_with_options<'r>(
        self,
        sources: &[EntryRef<'_>],
        target: impl Into<EntryRef<'r>> + Send,
        policy: ConflictPolicy,
    ) -> Result<(), ClientError> {
        transfer(
            self.client.config(),
            &self.client.http,
            sources,
            target.into(),
            policy,
            TransferKind::Move,
        )
        .await
    }

    /// 在原目录中重命名云端文件或目录。目标是单个名称。返回 [crate::RenameResult]，以回执中的实际名称和路径为准。
    ///
    /// # 条目定位
    /// 推荐路径和 ID。仅给 ID 时沿父目录逐层补全路径，再按路径复核身份。详见 [crate::EntryRef]。
    pub async fn rename<'r>(
        self,
        source: impl Into<EntryRef<'r>> + Send,
        target: &str,
    ) -> Result<crate::RenameResult, ClientError> {
        self.rename_with_options(source, target, ConflictPolicy::Reject)
            .await
    }

    /// 在原目录中重命名，返回 [crate::RenameResult]，以回执中的实际名称和路径为准。
    /// 名称相同时仍确认源条目存在，返回原条目及 `changed = false`。
    ///
    /// # 条目定位
    /// 推荐路径和 ID。仅给 ID 时沿父目录逐层补全路径，再按路径复核身份。详见 [crate::EntryRef]。
    pub async fn rename_with_options<'r>(
        self,
        source: impl Into<EntryRef<'r>> + Send,
        target: &str,
        policy: ConflictPolicy,
    ) -> Result<crate::RenameResult, ClientError> {
        rename::rename(
            self.client.config(),
            &self.client.http,
            Target::non_root(source.into())?,
            target,
            policy,
        )
        .await
    }
}

impl PersonalDrive<'_> {
    /// 仅轮询已提交的任务，最多等待 120 秒，不重发写入，也不触发执行回调。
    /// 按提交顺序返回带来源 ID 的结果，部分失败和证据不足均由逐项状态表示。
    ///
    /// 从持久化记录恢复任务。保留原账号、操作类型及源 ID 顺序。轮询失败或结果未知时，
    /// 保留任务记录供后续核实，避免再次提交整批写入。
    ///
    /// ```no_run
    /// # async fn recover(drive: cloud139::PersonalDrive<'_>, id: &str, sources: &[String]) -> Result<(), cloud139::ClientError> {
    /// use cloud139::execution::{BatchOperation, BatchItem, BatchTask};
    /// let task = BatchTask::new(id, sources, BatchOperation::Copy)?;
    /// for item in drive.wait_batch(&task).await? {
    ///     match item.status {
    ///         BatchItem::Done => println!("已完成"),
    ///         BatchItem::Failed => println!("该项失败"),
    ///         _ => println!("保留记录，等待核实"),
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn wait_batch(
        self,
        task: &crate::execution::BatchTask<'_>,
    ) -> Result<Vec<crate::execution::BatchItemResult>, ClientError> {
        use crate::client::api::personal::client::{ListingRetry, PersonalClient};
        let personal =
            PersonalClient::connect(self.client.config(), &self.client.http, ListingRetry::None)
                .await?;
        let results = personal
            .poll_batch(task.id, task.sources, task.operation.label(), true)
            .await?;
        Ok(task
            .sources
            .iter()
            .cloned()
            .zip(results)
            .map(|(entry_id, status)| crate::execution::BatchItemResult { entry_id, status })
            .collect())
    }
}
