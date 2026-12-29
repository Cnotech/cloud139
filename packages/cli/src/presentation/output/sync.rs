use crate::cli::OutputFormat;
use crate::error::CommandExit;
use crate::presentation::Present;
use crate::presentation::console::{Console, format_size, icon, stdout_text, visible};
use crate::presentation::format::frame::Frame;
use crate::presentation::operation::{ResultStatus, result_line};
use crate::presentation::progress::transfer::Transfers;
use cloud139::sync::{ChangeKind, SyncAction, SyncOutcome, SyncPlan, SyncTarget};
use console::measure_text_width as width;
use serde::Serialize;
use std::io::{self, Write};

const LABEL_WIDTH: usize = 12;

pub(crate) struct SyncOutput {
    source: String,
    destination: String,
    details: SyncDetails,
}

enum SyncDetails {
    Preview(Box<SyncPlan>),
    Outcome(Box<SyncOutcome>),
}

impl SyncOutput {
    pub(crate) fn preview(source: String, destination: String, plan: SyncPlan) -> Self {
        Self {
            source,
            destination,
            details: SyncDetails::Preview(Box::new(plan)),
        }
    }

    pub(crate) fn outcome(source: String, destination: String, outcome: SyncOutcome) -> Self {
        Self {
            source,
            destination,
            details: SyncDetails::Outcome(Box::new(outcome)),
        }
    }
}

impl Present for SyncOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        let (src, dest) = if console.format == OutputFormat::Text {
            (
                cloud139::display_path(&self.source),
                cloud139::display_path(&self.destination),
            )
        } else {
            (self.source.as_str(), self.destination.as_str())
        };
        match self.details {
            SyncDetails::Preview(plan) if console.format == OutputFormat::Text => {
                print_plan(&plan, src, dest)?;
            }
            SyncDetails::Preview(plan) => {
                emit_report(src, dest, &mut plan.preview_report(), console)?;
            }
            SyncDetails::Outcome(outcome) => {
                // 即使部分操作失败，也要先交付完整报告。
                let failed = outcome.failed();
                print_outcome(*outcome, src, dest, console)?;
                if failed > 0 {
                    return Err(CommandExit::new(1, format!("同步未完成: {failed} 个失败")).into());
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct PlanRow<'a> {
    index: usize,
    label: &'static str,
    color: &'static str,
    path: &'a str,
    reason: Option<&'a str>,
}

fn print_plan(plan: &SyncPlan, src: &str, dest: &str) -> io::Result<()> {
    stdout_text(|out, columns| {
        let title = if plan.is_verify() {
            "校验预览"
        } else {
            "同步预览"
        };
        let mark = if columns.is_some() { icon("🔍 ") } else { "" };
        let heading = format!("{mark}{title}  {} → {}", visible(src), visible(dest));
        let rows = plan.preview_actions().filter_map(|action| {
            let (idx, label, color) = match action {
                SyncAction::Upload {
                    replace_directory_id: Some(_),
                    ..
                } => (1, "~ 替换目录并移入回收站", "31"),
                SyncAction::Upload { change, .. } | SyncAction::Download { change, .. } => {
                    match change {
                        ChangeKind::New => (0, "+ 新增", "32"),
                        ChangeKind::Verify => (2, "? 校验", "36"),
                        _ => (1, "~ 更新", "33"),
                    }
                }
                SyncAction::CreateDir { .. } => (3, "+ 建目录", "34"),
                SyncAction::Delete {
                    target: SyncTarget::Cloud,
                    ..
                } => (4, "- 删除云端", "31"),
                SyncAction::Delete { .. } => (4, "- 删除本地", "31"),
                SyncAction::Conflict { .. } => (5, "! 冲突", "31"),
                SyncAction::Skip { .. } => (6, "", ""),
                _ => return None,
            };
            Some(PlanRow {
                index: idx,
                label,
                color,
                path: action.relative_path(),
                reason: match action {
                    SyncAction::Conflict { reason, .. } => Some(reason),
                    _ => None,
                },
            })
        });

        let removed = plan.replacement_descendants().map(|path| PlanRow {
            index: 4,
            label: "- 移入回收站",
            color: "31",
            path,
            reason: None,
        });
        let delayed = plan.deferred().map(|f| PlanRow {
            index: 7,
            label: "… 暂缓",
            color: "33",
            path: &f.path,
            reason: Some(&f.error),
        });
        write_preview(out, columns, &heading, rows.chain(removed).chain(delayed))
    })
}

fn write_preview<'a>(
    out: &mut dyn Write,
    columns: Option<usize>,
    heading: &str,
    rows: impl Iterator<Item = PlanRow<'a>> + Clone,
) -> io::Result<()> {
    // 先统计并测量，再逐行写出，避免为大型计划缓存全部路径。
    let mut counts = [0usize; 8];
    let mut body = 0;
    for row in rows.clone() {
        counts[row.index] += 1;
        if columns.is_some() && !row.label.is_empty() {
            let detail = row
                .reason
                .map_or(0, |reason| width("  ·  ") + width(&visible(reason)));
            body = body.max(LABEL_WIDTH + width(&visible(row.path)) + detail);
        }
    }
    let summary = counts_text(
        &[
            "新增",
            "更新",
            "校验",
            "建目录",
            "删除",
            "冲突",
            "跳过",
            "暂缓",
        ],
        &counts,
    );
    let available = columns.unwrap_or(0);
    let footer = preview_footer(&summary, available, heading, body);
    let needed = footer.lines().map(width).fold(body, usize::max) + 4;
    let frame = Frame::start(out, heading, available, needed, 72)?;
    for row in rows.filter(|row| !row.label.is_empty()) {
        let detail = row
            .reason
            .map(|reason| format!("  ·  {}", visible(reason)))
            .unwrap_or_default();
        let path = visible(row.path);
        let label = row.label;
        if columns.is_some() {
            let color = row.color;
            let pad = " ".repeat(LABEL_WIDTH - width(label));
            frame.row(
                out,
                &format!("\x1b[{color}m{label}\x1b[0m{pad}{path}{detail}"),
            )?;
        } else {
            writeln!(out, "{label}  {path}{detail}")?;
        }
    }
    if body > 0 {
        frame.separator(out)?;
    }
    for line in footer.lines() {
        frame.row(out, line)?;
    }
    frame.finish(out)
}

fn preview_footer(summary: &str, columns: usize, title: &str, body: usize) -> String {
    let footer = format!("{summary}  ·  未执行更改");
    // 统计按整项换行，不拆路径。标题或明细放不下时保持原有无框布局。
    if width(title) + 5 > columns || body + 4 > columns || width(&footer) + 4 <= columns {
        return footer;
    }
    let mut lines = vec![String::new()];
    for item in summary.split('，') {
        let line = lines.last_mut().unwrap();
        if line.is_empty() {
            line.push_str(item);
        } else if width(line) + width("，") + width(item) + 4 <= columns {
            line.push('，');
            line.push_str(item);
        } else {
            lines.push(item.to_owned());
        }
    }
    lines.push("未执行更改".into());
    lines.join("\n")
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

fn print_outcome(
    outcome: SyncOutcome,
    source: &str,
    destination: &str,
    console: Console,
) -> anyhow::Result<()> {
    let mut report = outcome;
    if console.format != OutputFormat::Text {
        return emit_report(source, destination, &mut report, console);
    }
    let ok = report.is_success();
    let deleted = report.deleted + report.deleted_dirs;
    let (label, completed, stats) = if !report.verify {
        let summary = &report;
        let mut stats = counts_text(
            &["传输", "建目录", "删除", "跳过", "失败"],
            &[
                summary.transferred(),
                summary.created_dirs,
                deleted,
                summary.skipped_entries(),
                summary.failed(),
            ],
        );
        if summary.transferred() > 0 {
            stats.push_str(&format!("  ·  {}", format_size(summary.bytes)));
        }
        (
            "同步完成",
            summary.transferred() + summary.created_dirs + deleted,
            stats,
        )
    } else {
        (
            "校验完成",
            report.uploaded + report.created_dirs + deleted + report.skipped,
            counts_text(
                &[
                    "源文件",
                    "上传",
                    "建目录",
                    "跳过",
                    "删除",
                    "缺少可比哈希",
                    "失败",
                ],
                &[
                    report.objects,
                    report.uploaded,
                    report.created_dirs,
                    report.skipped,
                    deleted,
                    report.hash_missing,
                    report.failures.len(),
                ],
            ),
        )
    };
    let (label, status) = if ok {
        (label, ResultStatus::Success)
    } else if completed > 0 {
        ("部分完成", ResultStatus::Partial)
    } else {
        ("全部失败", ResultStatus::Failed)
    };
    result_line(
        label,
        &format!("{source} → {destination}  ·  {stats}"),
        status,
    )?;
    Ok(())
}

fn emit_report(
    source: &str,
    destination: &str,
    report: &mut SyncOutcome,
    console: Console,
) -> anyhow::Result<()> {
    #[derive(Serialize)]
    struct Output<'a> {
        source: &'a str,
        destination: &'a str,
        #[serde(flatten)]
        report: &'a SyncOutcome,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(columns: Option<usize>, title: &str, rows: &[PlanRow<'_>]) -> String {
        let mut out = Vec::new();
        write_preview(&mut out, columns, title, rows.iter().copied()).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn preview_frames_changes_and_wraps_counts_at_item_boundaries() {
        let title = "🔍 同步预览  资料 → cloud:/备份";
        let rows = [
            (3, "+ 建目录", "子目录"),
            (0, "+ 新增", "计划.txt"),
            (1, "~ 更新", "说明.txt"),
            (4, "- 删除云端", "旧版.txt"),
            (6, "", "相同.txt"),
        ]
        .map(|(index, label, path)| PlanRow {
            index,
            label,
            color: "32",
            path,
            reason: None,
        });
        for columns in [48, 72, 74, 80, 120] {
            let text = preview(Some(columns), title, &rows);
            let plain = console::strip_ansi_codes(&text);
            let frame = width(plain.lines().next().unwrap());
            assert!(
                frame <= columns && text.lines().all(|line| width(line) == frame),
                "{text}"
            );
            assert!(plain.starts_with(&format!("╭─ {title} ")));
            assert!(plain.contains("│ - 删除云端  旧版.txt") && !plain.contains("相同.txt"));
            assert!(plain.contains("├─") && plain.ends_with("╯\n"));
            assert!(plain.contains("跳过 1 项") && plain.contains("未执行更改"));
            assert_eq!(plain.contains("跳过 1 项  ·  未执行更改"), columns >= 74);
        }
    }

    #[test]
    fn preview_keeps_empty_plans_compact_and_long_conflicts_complete() {
        let title = "校验预览  资料 → cloud:/备份";
        let empty = preview(Some(80), title, &[]);
        assert!(empty.contains("╭─") && empty.contains("无变化  ·  未执行更改"));
        assert_eq!(empty.lines().count(), 3);
        let rows = [PlanRow {
            index: 5,
            label: "! 冲突",
            color: "31",
            path: "子目录/说明\n.txt",
            reason: Some("存在同名的不同类型条目，无法安全替换"),
        }];
        let wide = preview(Some(80), title, &rows);
        let frame = width(wide.lines().next().unwrap());
        assert!(
            wide.contains("╭─")
                && (73..=80).contains(&frame)
                && wide.lines().all(|line| width(line) == frame),
            "{wide}"
        );
        let narrow = preview(Some(48), title, &rows);
        assert!(!narrow.contains('│') && !narrow.contains('╭'));
        assert!(narrow.contains(r"子目录/说明\n.txt  ·  存在同名的不同类型条目，无法安全替换"));
        assert_eq!(
            preview(None, title, &[]),
            format!("{title}\n无变化  ·  未执行更改\n")
        );
    }
}
