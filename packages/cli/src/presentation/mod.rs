pub(crate) mod confirmation;
pub(crate) mod console;
mod frame;
mod list;
pub(crate) mod login;
mod modified_time;
pub(crate) mod operation;
pub(crate) mod progress;
mod quota;
mod search;
mod sync;
mod table;
mod terminal_progress;
pub(crate) mod transfer;

use self::console::Console;
use self::operation::OperationResult;
use self::transfer::Transfers;
use crate::cli::SearchArgs;
use crate::error::CommandExit;
use cloud139::sync::{SyncOutcome, SyncPlan};
use cloud139::{ListResult, SearchPage, StorageQuota};

/// 命令交付给展示层的结果，各类结果保留各自的输出格式。
pub(crate) enum CommandResult {
    Operation(OperationResult),
    Quota(StorageQuota),
    Directory {
        result: ListResult,
        pagination: (i32, i32),
        output: Option<String>,
    },
    Tree {
        results: Vec<ListResult>,
        output: Option<String>,
    },
    Search {
        result: SearchPage,
        args: SearchArgs,
    },
    SyncPreview {
        plan: Box<SyncPlan>,
        source: String,
        destination: String,
        verify: bool,
        blocked: bool,
    },
    Sync {
        outcome: Box<SyncOutcome>,
        source: String,
        destination: String,
        failure: Option<CommandExit>,
    },
}

impl CommandResult {
    pub(crate) fn present(self, console: Console, transfers: &Transfers) -> anyhow::Result<()> {
        match self {
            Self::Operation(result) => result.present(console, transfers),
            Self::Quota(quota) => quota::QuotaOutput::from(quota).present(console),
            Self::Directory {
                result,
                pagination,
                output,
            } => list::present_directory(&result, pagination, output.as_deref(), console),
            Self::Tree { results, output } => {
                list::present_tree(&results, output.as_deref(), console)
            }
            Self::Search { result, args } => search::present(&result, &args, console),
            Self::SyncPreview {
                plan,
                source,
                destination,
                verify,
                blocked,
            } => {
                sync::print_plan(plan.actions(), &source, &destination, verify, blocked)?;
                Ok(())
            }
            Self::Sync {
                outcome,
                source,
                destination,
                failure,
            } => {
                // 即使部分操作失败，也要先交付完整报告。
                sync::print_outcome(*outcome, &source, &destination, console)?;
                if let Some(error) = failure {
                    return Err(error.into());
                }
                Ok(())
            }
        }
    }
}
