use crate::cli::OutputFormat;
use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::format::modified_time;
use crate::presentation::format::table::{Row, Table};
use crate::presentation::progress::transfer::Transfers;
use anyhow::Context;
use chrono::{DateTime, Utc};
use cloud139::{Entry, EntryKind, list::ListResult};
use serde::Serialize;
use serde_json::json;
use std::fs;

pub(crate) struct ListOutput {
    listing: Listing,
    output: Option<String>,
}

enum Listing {
    Directory(ListResult, (i32, i32)),
    Tree(Vec<ListResult>),
}

impl ListOutput {
    pub(crate) fn directory(
        result: ListResult,
        pagination: (i32, i32),
        output: Option<String>,
    ) -> Self {
        Self {
            listing: Listing::Directory(result, pagination),
            output,
        }
    }

    pub(crate) fn tree(results: Vec<ListResult>, output: Option<String>) -> Self {
        Self {
            listing: Listing::Tree(results),
            output,
        }
    }
}

impl Present for ListOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        let output = self.output.as_deref();
        match &self.listing {
            Listing::Directory(result, pagination) => {
                present_directory(result, *pagination, output, console)
            }
            Listing::Tree(results) => present_tree(results, output, console),
        }
    }
}

fn render_list(result: &ListResult, pagination: Option<(i32, i32)>) -> anyhow::Result<()> {
    Table {
        directory: result.path.as_deref(),
        keyword: "",
        total: result.total.context("列表结果缺少总数")? as u64,
        pagination,
        items: result
            .items
            .iter()
            .map(|item| Row {
                name: &item.name,
                path: &item.name,
                folder: item.kind == EntryKind::Folder,
                size: item.size,
                modified: item.modified,
            })
            .collect(),
    }
    .print()?;
    Ok(())
}

#[derive(Serialize)]
struct JsonListOutput {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_size: Option<i32>,
    total: i32,
    items: Vec<JsonEntry>,
}

#[derive(Serialize)]
struct JsonEntry {
    name: String,
    path: String,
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

fn list_json(
    result: &ListResult,
    pagination: Option<(i32, i32)>,
) -> anyhow::Result<JsonListOutput> {
    let (page, page_size) = match pagination {
        Some((page, page_size)) => (Some(page), Some(page_size)),
        None => (None, None),
    };
    let path = result.path.as_deref().context("列表结果缺少云端路径")?;
    let items = result
        .items
        .iter()
        .map(|item| item_json(path, item))
        .collect();

    Ok(JsonListOutput {
        path: path.to_owned(),
        page,
        page_size,
        total: result.total.context("列表结果缺少总数")?,
        items,
    })
}

fn item_json(directory: &str, item: &Entry) -> JsonEntry {
    JsonEntry {
        name: item.name.clone(),
        path: format!("{}/{}", directory.trim_end_matches('/'), item.name),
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

fn present_directory(
    result: &ListResult,
    pagination: (i32, i32),
    output: Option<&str>,
    console: Console,
) -> anyhow::Result<()> {
    let pagination = Some(pagination);
    if let Some(output) = output {
        export_json(output, &list_json(result, pagination)?)?;
    }
    display_directory(result, pagination, console)
}

fn present_tree(
    results: &[ListResult],
    output: Option<&str>,
    console: Console,
) -> anyhow::Result<()> {
    if console.format == OutputFormat::Json || output.is_some() {
        let values: Vec<_> = results
            .iter()
            .map(|result| list_json(result, None))
            .collect::<anyhow::Result<_>>()?;
        if let Some(output) = output {
            export_json(output, &values)?;
        }
        if console.format == OutputFormat::Json {
            return console.result(&values);
        }
    }
    for result in results {
        display_directory(result, None, console)?;
    }
    Ok(())
}

fn display_directory(
    result: &ListResult,
    pagination: Option<(i32, i32)>,
    console: Console,
) -> anyhow::Result<()> {
    match console.format {
        OutputFormat::Text => render_list(result, pagination)?,
        OutputFormat::Json => console.result(list_json(result, pagination)?)?,
        OutputFormat::Ndjson => {
            let path = result.path.as_deref().context("列表结果缺少云端路径")?;
            console.event(
                "list_directory",
                json!({
                    "path": path,
                    "total": result.total.context("列表结果缺少总数")?,
                    "page": pagination.map(|(page, _)| page),
                    "page_size": pagination.map(|(_, size)| size)
                }),
            )?;
            for item in &result.items {
                console.event(
                    "list_entry",
                    json!({
                        "directory": path,
                        "entry": item_json(path, item)
                    }),
                )?;
            }
        }
    }
    Ok(())
}

fn export_json(path: &str, value: &impl Serialize) -> anyhow::Result<()> {
    fs::write(path, serde_json::to_string_pretty(value)?)
        .with_context(|| format!("无法写入列表文件 {}", cloud139::display_path(path)))?;
    Ok(())
}
