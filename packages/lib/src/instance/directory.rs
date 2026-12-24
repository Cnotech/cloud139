use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target};
use crate::services::{
    mkdir::{self, MkdirMode},
    rename,
    transfer::{TransferKind, transfer},
};

/// 复制、移动和重命名遇到同名条目时的处理方式。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct ConflictOptions {
    /// 同名双方都是文件时允许提交操作。涉及目录的冲突会报错。
    pub allow_file_conflict: bool,
}

impl ConflictOptions {
    /// 允许在文件同名时提交操作。
    pub fn allow_file_conflict() -> Self {
        Self {
            allow_file_conflict: true,
        }
    }
}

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

    /// 创建云端目录及缺失的父目录。目标目录已存在时也视为成功。
    /// 如需判断本次是否创建了目标目录，请使用 [`Self::mkdir_all_with_status`]。
    pub async fn mkdir_all(self, path: &str) -> Result<(), ClientError> {
        self.mkdir_all_with_status(path).await.map(|_| ())
    }

    /// 创建云端目录及缺失的父目录，返回本次是否创建了目标目录。
    /// 目标目录已存在时返回 `false`，包括根目录。路径中遇到同名文件时返回错误。
    pub async fn mkdir_all_with_status(self, path: &str) -> Result<bool, ClientError> {
        mkdir::mkdir(
            self.client.config(),
            &self.client.http,
            path,
            MkdirMode::Parents,
        )
        .await
    }

    /// 批量复制并等待全部条目完成。遇到同名条目时返回错误。
    /// 源切片可以混合路径和 ID。按 ID 复制或移动时，先反查路径，再核对路径仍指向原条目。
    pub async fn copy<'r>(
        self,
        sources: &[EntryRef<'_>],
        target: impl Into<EntryRef<'r>> + Send,
    ) -> Result<(), ClientError> {
        self.copy_with_options(sources, target, ConflictOptions::default())
            .await
    }

    /// 批量复制并等待云端确认全部条目成功。部分成功也会返回错误。
    /// 等待最多 120 秒。超时后任务可能仍在执行，请先核对云端状态再决定是否重试。
    pub async fn copy_with_options<'r>(
        self,
        sources: &[EntryRef<'_>],
        target: impl Into<EntryRef<'r>> + Send,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        transfer(
            self.client.config(),
            &self.client.http,
            sources,
            target.into(),
            options.allow_file_conflict,
            TransferKind::Copy,
        )
        .await
    }

    /// 批量移动并等待全部条目完成。遇到同名条目时返回错误。
    pub async fn move_entries<'r>(
        self,
        sources: &[EntryRef<'_>],
        target: impl Into<EntryRef<'r>> + Send,
    ) -> Result<(), ClientError> {
        self.move_entries_with_options(sources, target, ConflictOptions::default())
            .await
    }

    /// 批量移动并等待云端确认全部条目成功。部分成功也会返回错误。
    /// 等待最多 120 秒。超时后任务可能仍在执行，请先核对云端状态再决定是否重试。
    pub async fn move_entries_with_options<'r>(
        self,
        sources: &[EntryRef<'_>],
        target: impl Into<EntryRef<'r>> + Send,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        transfer(
            self.client.config(),
            &self.client.http,
            sources,
            target.into(),
            options.allow_file_conflict,
            TransferKind::Move,
        )
        .await
    }

    /// 在原目录中重命名云端文件或目录。目标是单个名称。
    pub async fn rename<'r>(
        self,
        source: impl Into<EntryRef<'r>> + Send,
        target: &str,
    ) -> Result<(), ClientError> {
        self.rename_with_options(source, target, ConflictOptions::default())
            .await
    }

    /// 在原目录中重命名云端文件或目录，可允许同名文件冲突。
    pub async fn rename_with_options<'r>(
        self,
        source: impl Into<EntryRef<'r>> + Send,
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        self.rename_if_changed(source, target, options)
            .await
            .map(|_| ())
    }

    /// 在原目录中重命名，返回是否提交了改名请求。
    /// 名称相同时仍确认源条目存在，成功后返回 `false`。
    pub async fn rename_if_changed<'r>(
        self,
        source: impl Into<EntryRef<'r>> + Send,
        target: &str,
        options: ConflictOptions,
    ) -> Result<bool, ClientError> {
        rename::rename(
            self.client.config(),
            &self.client.http,
            Target::non_root(source.into())?,
            target,
            options.allow_file_conflict,
        )
        .await
    }
}
