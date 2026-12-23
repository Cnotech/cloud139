use super::console::Console;
use super::modified_time;
use crate::cli::OutputFormat;
use crate::print;
use chrono::{DateTime, Utc};
use cloud139::{EntryKind, FileItem, ListResult};
use serde::Serialize;
use serde_json::json;
use std::fs;

pub(crate) fn format_size(size: u64) -> String {
    if size < 1024 {
        format!("{} B", size)
    } else if size < 1024 * 1024 {
        format!("{:.2} KB", size as f64 / 1024.0)
    } else if size < 1024 * 1024 * 1024 {
        format!("{:.2} MB", size as f64 / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB", size as f64 / 1024.0 / 1024.0 / 1024.0)
    }
}

fn render_list(result: &ListResult) {
    print!("\n文件列表 ({}):", result.path);
    print!(
        "{:<40} {:>15} {:<20}",
        "名称",
        "大小",
        modified_time::HEADER
    );
    print!("{}", "-".repeat(80));

    for item in &result.items {
        let marker = match item.kind {
            EntryKind::Folder => "d",
            EntryKind::File => "-",
            _ => "?",
        };

        print!(
            "{} {:<38} {:>15} {:<20}",
            marker,
            item.name,
            format_size(item.size.unwrap_or_default()),
            modified_time::text(item.modified)
        );
    }
}

#[derive(Serialize)]
struct JsonListOutput {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_size: Option<i32>,
    total: i32,
    items: Vec<JsonFileItem>,
}

#[derive(Serialize)]
struct JsonFileItem {
    name: String,
    #[serde(rename = "type")]
    file_type: String,
    size: u64,
    #[serde(serialize_with = "modified_time::serialize_utc")]
    modified: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_hash_algorithm: Option<String>,
}

fn list_json(result: &ListResult, pagination: Option<(i32, i32)>) -> impl Serialize {
    let (page, page_size) = match pagination {
        Some((page, page_size)) => (Some(page), Some(page_size)),
        None => (None, None),
    };
    let items = result.items.iter().map(item_json).collect();

    JsonListOutput {
        path: result.path.clone(),
        page,
        page_size,
        total: result.total,
        items,
    }
}

fn item_json(item: &FileItem) -> JsonFileItem {
    JsonFileItem {
        name: item.name.clone(),
        file_type: match item.kind {
            EntryKind::Folder => "folder".to_string(),
            EntryKind::File => "file".to_string(),
            _ => "unknown".to_string(),
        },
        size: item.size.unwrap_or_default(),
        modified: item.modified,
        content_hash: item.content_hash.clone(),
        content_hash_algorithm: item.content_hash_algorithm.clone(),
    }
}

pub(crate) fn present_directory(
    result: &ListResult,
    pagination: (i32, i32),
    output: Option<&str>,
    console: Console,
) -> anyhow::Result<()> {
    let pagination = Some(pagination);
    display_directory(result, pagination, console)?;
    if let Some(output) = output {
        export_json(output, &list_json(result, pagination))?;
    }
    Ok(())
}

pub(crate) fn present_tree(
    results: &[ListResult],
    output: Option<&str>,
    console: Console,
) -> anyhow::Result<()> {
    let json_stdout = console.format == OutputFormat::Json;
    if !json_stdout {
        for result in results {
            display_directory(result, None, console)?;
        }
    }
    if json_stdout || output.is_some() {
        let values: Vec<_> = results
            .iter()
            .map(|result| list_json(result, None))
            .collect();
        if json_stdout {
            console.result(&values)?;
        }
        if let Some(output) = output {
            export_json(output, &values)?;
        }
    }
    Ok(())
}

fn display_directory(
    result: &ListResult,
    pagination: Option<(i32, i32)>,
    console: Console,
) -> anyhow::Result<()> {
    match console.format {
        OutputFormat::Text => render_list(result),
        OutputFormat::Json => console.result(list_json(result, pagination))?,
        OutputFormat::Ndjson => {
            console.event(
                "list_directory",
                json!({
                    "path": result.path,
                    "total": result.total,
                    "page": pagination.map(|(page, _)| page),
                    "page_size": pagination.map(|(_, size)| size)
                }),
            )?;
            for item in &result.items {
                console.event(
                    "list_entry",
                    json!({
                        "directory": result.path,
                        "entry": item_json(item)
                    }),
                )?;
            }
        }
    }
    Ok(())
}

fn export_json(path: &str, value: &impl Serialize) -> anyhow::Result<()> {
    fs::write(path, serde_json::to_string_pretty(value)?)?;
    Ok(())
}
