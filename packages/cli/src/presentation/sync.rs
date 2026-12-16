use super::console::Console;
use crate::cli::OutputFormat;
use crate::{success, warn};
use cloud139::sync::{ChangeKind, SyncAction, SyncOutcome, SyncReport, SyncSummary};
use serde::Serialize;

/// 将同步操作格式化为一行文本。预览时附加标记。
fn format_action_line(action: &SyncAction, dry_run: bool) -> String {
    let prefix = if dry_run { "(DRY RUN) " } else { "" };
    match action {
        SyncAction::Upload {
            rel_path, change, ..
        }
        | SyncAction::Download {
            rel_path, change, ..
        } => {
            format!("{}{} {}", prefix, change_marker(*change), rel_path)
        }
        SyncAction::CreateDir { rel_path, .. } => format!("{}cd+++++++++ {}", prefix, rel_path),
        SyncAction::Delete { rel_path, .. } => format!("{}*deleting   {}", prefix, rel_path),
        SyncAction::Skip { rel_path, .. } => format!("{}skipping    {}", prefix, rel_path),
        SyncAction::Conflict {
            rel_path, reason, ..
        } => {
            format!("{prefix}*conflict    {rel_path}：{reason}")
        }
        _ => format!("{prefix}{}", action.relative_path()),
    }
}

fn change_marker(change: ChangeKind) -> &'static str {
    match change {
        ChangeKind::New => ">f+++++++++",
        ChangeKind::SizeOrTime => ">f.st......",
        ChangeKind::Verify => "?f.sha256..",
        _ => "?f.........",
    }
}

pub(crate) fn print_action(action: &SyncAction) {
    crate::step!("{}", format_action_line(action, false));
}

pub(crate) fn print_plan(actions: &[SyncAction]) {
    for action in actions
        .iter()
        .filter(|action| !matches!(action, SyncAction::Skip { .. }))
    {
        crate::step!("{}", format_action_line(action, true));
    }
}

pub(crate) fn print_outcome(
    outcome: SyncOutcome,
    source: &str,
    destination: &str,
    dry_run: bool,
    console: Console,
) -> anyhow::Result<()> {
    match outcome {
        SyncOutcome::Summary(summary) => print_summary(&summary, dry_run),
        SyncOutcome::Report(mut report) if console.format != OutputFormat::Text => {
            emit_report(source, destination, &mut report, console)?;
        }
        SyncOutcome::Report(report) => {
            let label = if dry_run {
                "校验计划"
            } else {
                "校验汇总"
            };
            crate::info!(
                "{label}: {} 个源文件，{} 个上传，{} 个跳过，{} 个删除，{} 个缺少可比哈希，{} 个失败",
                report.objects,
                report.uploaded,
                report.skipped,
                report.deleted,
                report.hash_missing,
                report.failures.len(),
            );
        }
        _ => anyhow::bail!("无法处理当前同步结果"),
    }
    Ok(())
}

fn emit_report(
    source: &str,
    destination: &str,
    report: &mut SyncReport,
    console: Console,
) -> anyhow::Result<()> {
    #[derive(Serialize)]
    struct Output<'a> {
        source: &'a str,
        destination: &'a str,
        #[serde(flatten)]
        report: &'a SyncReport,
    }

    report.sort_paths();
    if console.format == OutputFormat::Ndjson {
        for action in &report.plan {
            console.event("sync_plan", action)?;
        }
    }
    console.result(Output {
        source,
        destination,
        report,
    })?;
    Ok(())
}

/// 打印同步结果摘要。
fn print_summary(summary: &SyncSummary, dry_run: bool) {
    let mut parts = Vec::new();
    if summary.transferred > 0 {
        parts.push(format!("{} 个文件传输", summary.transferred));
    }
    if summary.created_dirs > 0 {
        parts.push(format!("{} 个目录创建", summary.created_dirs));
    }
    if summary.deleted > 0 {
        parts.push(format!("{} 个删除", summary.deleted));
    }
    if summary.skipped > 0 {
        parts.push(format!("{} 个跳过", summary.skipped));
    }
    if summary.failed > 0 {
        parts.push(format!("{} 个失败", summary.failed));
    }
    if dry_run {
        crate::info!(
            "同步计划: {}",
            if parts.is_empty() {
                "无变化".to_owned()
            } else {
                parts.join(", ")
            }
        );
    } else if parts.is_empty() {
        success!("同步完成: 无变化");
    } else if summary.failed > 0 {
        warn!("同步未完成: {}", parts.join(", "));
    } else {
        success!("同步完成: {}", parts.join(", "));
    }
}
