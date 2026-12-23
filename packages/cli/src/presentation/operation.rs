use super::Present;
use super::console::{Console, icon, stdout_text, visible};
use super::transfer::Transfers;
use crate::cli::OutputFormat;
use serde::Serialize;
use std::io::{self, IsTerminal, Write};

/// 各命令共享的结构化操作结果。
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum OperationResult {
    Saved {
        config_path: String,
    },
    Completed {
        #[serde(skip)]
        path: String,
    },
    UrlResolved {
        url: String,
    },
    Cancelled {
        path: String,
    },
    Trashed {
        path: String,
    },
    DirectoryReady {
        path: String,
    },
    Accepted {
        target: String,
        #[serde(skip)]
        sources: Vec<String>,
    },
    Unchanged {
        name: String,
        #[serde(skip)]
        source: String,
    },
    Renamed {
        name: String,
        #[serde(skip)]
        source: String,
    },
}

impl Present for OperationResult {
    fn present(self: Box<Self>, console: Console, transfers: &Transfers) -> anyhow::Result<()> {
        if console.format != OutputFormat::Text {
            return console.result(self);
        }
        let directory = |path: &str| format!("{}/", path.trim_end_matches('/'));
        let (label, details) = match *self {
            Self::Saved { config_path } => ("登录成功", format!("配置已保存到 {config_path}")),
            Self::UrlResolved { url } => {
                stdout_text(|out, _| writeln!(out, "{}", visible(&url)))?;
                return Ok(());
            }
            Self::Completed { path } => (
                if console.command == "upload" {
                    "上传完成"
                } else {
                    "下载完成"
                },
                format!("{path}  ·  {}", transfers.summary()),
            ),
            Self::Cancelled { .. } => {
                let stderr = io::stderr();
                let mark = if stderr.is_terminal() {
                    icon("🚫 ")
                } else {
                    ""
                };
                writeln!(stderr.lock(), "{mark}已取消删除")?;
                return Ok(());
            }
            Self::Trashed { path } => ("已移入回收站", path),
            Self::DirectoryReady { path } => ("目录已就绪", directory(&path)),
            Self::Accepted { target, sources } => {
                let source = if sources.len() == 1 {
                    sources[0].clone()
                } else {
                    format!("{} 项", sources.len())
                };
                (
                    if console.command == "cp" {
                        "已提交复制"
                    } else {
                        "已提交移动"
                    },
                    format!("{source} → {}", directory(&target)),
                )
            }
            Self::Unchanged { source, .. } => ("名称未变", source),
            Self::Renamed { name, source } => ("已重命名", format!("{source} → {name}")),
        };
        result_line(label, &details, ResultStatus::Success)?;
        Ok(())
    }
}

pub(super) enum ResultStatus {
    Success,
    Partial,
    Failed,
}

pub(super) fn result_line(label: &str, details: &str, status: ResultStatus) -> std::io::Result<()> {
    stdout_text(|out, cols| {
        let details = visible(details);
        if cols.is_some() {
            let (mark, color) = match status {
                ResultStatus::Success => ("✅ ", "32"),
                ResultStatus::Partial => ("⚠️  ", "33"),
                ResultStatus::Failed => ("❌ ", "31"),
            };
            writeln!(
                out,
                "{}\x1b[1;{color}m{label}\x1b[0m  {details}",
                icon(mark)
            )
        } else {
            writeln!(out, "{label}  {details}")
        }
    })
}
