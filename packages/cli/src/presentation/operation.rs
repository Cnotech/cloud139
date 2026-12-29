use super::console::{Console, icon, stdout_text, visible};
use super::progress::transfer::Transfers;
use crate::cli::OutputFormat;
use serde_json::json;

pub(super) fn directory(path: &str) -> String {
    format!("{}/", path.trim_end_matches('/'))
}

pub(super) fn batch_transfer(
    console: Console,
    label: &str,
    sources: &[String],
    target: &str,
) -> anyhow::Result<()> {
    if console.format != OutputFormat::Text {
        return console.result(json!({"status": "completed", "target": target}));
    }
    let source = match sources {
        [source] => source.clone(),
        _ => format!("{} 项", sources.len()),
    };
    success(label, &format!("{source} → {}", directory(target)))
}

pub(super) fn completed(
    console: Console,
    transfers: &Transfers,
    label: &str,
    path: &str,
) -> anyhow::Result<()> {
    if console.format != OutputFormat::Text {
        return console.result(json!({"status": "completed"}));
    }
    let summary = transfers.summary();
    if summary.is_empty() {
        return success(label, path);
    }
    success(label, &format!("{path}  ·  {summary}"))
}

pub(super) fn success(label: &str, details: &str) -> anyhow::Result<()> {
    result_line(label, details, ResultStatus::Success)?;
    Ok(())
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
