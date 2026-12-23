use super::PersonalDrive;
use crate::error::ClientError;
use crate::services::{
    directory,
    mkdir::{self, MkdirMode},
    rename,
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
    }

    /// 创建云端目录及缺失的父目录。目标目录已存在时也视为成功。
    pub async fn mkdir_all(self, path: &str) -> Result<(), ClientError> {
        mkdir::mkdir(
            self.client.config(),
            &self.client.http,
            path,
            MkdirMode::Parents,
        )
        .await
    }

    /// 提交云端批量复制任务，遇到同名条目时返回错误。
    pub async fn copy(self, sources: &[String], target: &str) -> Result<(), ClientError> {
        self.copy_with_options(sources, target, ConflictOptions::default())
            .await
    }

    /// 提交云端批量复制任务。成功表示服务端已接受任务。
    pub async fn copy_with_options(
        self,
        sources: &[String],
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        directory::transfer(
            self.client.config(),
            &self.client.http,
            sources,
            target,
            options.allow_file_conflict,
            false,
        )
        .await
    }

    /// 提交云端批量移动任务，遇到同名条目时返回错误。
    pub async fn move_entries(self, sources: &[String], target: &str) -> Result<(), ClientError> {
        self.move_entries_with_options(sources, target, ConflictOptions::default())
            .await
    }

    /// 提交云端批量移动任务。成功表示服务端已接受任务。
    pub async fn move_entries_with_options(
        self,
        sources: &[String],
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        directory::transfer(
            self.client.config(),
            &self.client.http,
            sources,
            target,
            options.allow_file_conflict,
            true,
        )
        .await
    }

    /// 在原目录中重命名云端文件或目录。目标是单个名称。
    pub async fn rename(self, source: &str, target: &str) -> Result<(), ClientError> {
        self.rename_with_options(source, target, ConflictOptions::default())
            .await
    }

    /// 在原目录中重命名云端文件或目录，可允许同名文件冲突。
    pub async fn rename_with_options(
        self,
        source: &str,
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        self.rename_if_changed(source, target, options)
            .await
            .map(|_| ())
    }

    /// 在原目录中重命名，返回是否提交了改名请求。
    /// 名称相同时仍确认源条目存在，成功后返回 `false`。
    pub async fn rename_if_changed(
        self,
        source: &str,
        target: &str,
        options: ConflictOptions,
    ) -> Result<bool, ClientError> {
        rename::rename(
            self.client.config(),
            &self.client.http,
            source,
            target,
            options.allow_file_conflict,
        )
        .await
    }
}
