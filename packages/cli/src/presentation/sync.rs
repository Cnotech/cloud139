use super::console::{Console, format_size, icon, stdout_text, visible};
use super::operation::result_line;
use crate::cli::OutputFormat;
use cloud139::sync::{ChangeKind, SyncAction, SyncOutcome, SyncReport, SyncTarget};
use serde::Serialize;

pub(crate) fn print_plan(
    actions: &[SyncAction],
    src: &str,
    dest: &str,
    verify: bool,
) -> std::io::Result<()> {
    stdout_text(|out, columns| {
        let terminal = columns.is_some();
        let title = if verify {
            "校验预览"
        } else {
            "同步预览"
        };
        let mark = if terminal { icon("🔍 ") } else { "" };
        writeln!(out, "{mark}{title}  {} → {}", visible(src), visible(dest))?;
        let mut counts = [0usize; 7];
        let blocked = actions.iter().any(SyncAction::is_conflict);
        for action in actions {
            let (idx, sign, verb, color) = match action {
                SyncAction::Upload { change, .. } | SyncAction::Download { change, .. } => {
                    match change {
                        ChangeKind::New => (0, "+", "新增", "32"),
                        ChangeKind::Verify => (2, "?", "校验", "36"),
                        _ => (1, "~", "更新", "33"),
                    }
                }
                SyncAction::CreateDir { .. } => (3, "+", "建目录", "34"),
                SyncAction::Delete { .. } if blocked => continue,
                SyncAction::Delete {
                    target: SyncTarget::Cloud,
                    ..
                } => (4, "-", "删除云端", "31"),
                SyncAction::Delete { .. } => (4, "-", "删除本地", "31"),
                SyncAction::Conflict { .. } => (5, "!", "冲突", "31"),
                SyncAction::Skip { .. } => {
                    counts[6] += 1;
                    continue;
                }
                _ => continue,
            };
            counts[idx] += 1;
            let detail = match action {
                SyncAction::Conflict { reason, .. } => format!("  ·  {}", visible(reason)),
                _ => String::new(),
            };
            let label = format!("{sign} {verb}");
            let path = visible(action.relative_path());
            if terminal {
                let pad = " ".repeat(12 - console::measure_text_width(&label));
                writeln!(out, "\x1b[{color}m{label}\x1b[0m{pad}{path}{detail}")?;
            } else {
                writeln!(out, "{label}  {path}{detail}")?;
            }
        }
        let summary = counts_text(
            &["新增", "更新", "校验", "建目录", "删除", "冲突", "跳过"],
            &counts,
        );
        writeln!(out, "{summary}  ·  未执行更改")
    })
}

fn counts_text(labels: &[&str], counts: &[usize]) -> String {
    let parts: Vec<_> = labels
        .iter()
        .zip(counts)
        .filter(|(_, n)| **n > 0)
        .map(|(name, n)| format!("{name} {n} 项"))
        .collect();
    if parts.is_empty() {
        "无变化".to_owned()
    } else {
        parts.join("，")
    }
}

pub(crate) fn print_outcome(
    outcome: SyncOutcome,
    source: &str,
    destination: &str,
    dry_run: bool,
    console: Console,
) -> anyhow::Result<()> {
    if dry_run && console.format == OutputFormat::Text {
        return Ok(());
    }
    let ok = outcome.failed() == 0;
    let (label, stats) = match outcome {
        SyncOutcome::Summary(summary) => {
            let mut stats = counts_text(
                &["传输", "建目录", "删除", "跳过", "失败"],
                &[
                    summary.transferred,
                    summary.created_dirs,
                    summary.deleted,
                    summary.skipped,
                    summary.failed,
                ],
            );
            if summary.transferred > 0 {
                stats.push_str(&format!("  ·  {}", format_size(summary.bytes)));
            }
            ("同步完成", stats)
        }
        SyncOutcome::Report(mut report) if console.format != OutputFormat::Text => {
            return emit_report(source, destination, &mut report, console);
        }
        SyncOutcome::Report(report) => (
            "校验完成",
            counts_text(
                &["源文件", "上传", "跳过", "删除", "缺少可比哈希", "失败"],
                &[
                    report.objects,
                    report.uploaded,
                    report.skipped,
                    report.deleted,
                    report.hash_missing,
                    report.failures.len(),
                ],
            ),
        ),
        _ => anyhow::bail!("无法处理当前同步结果"),
    };
    result_line(
        if ok { label } else { "部分完成" },
        &format!("{source} → {destination}  ·  {stats}"),
        ok,
    )?;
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
