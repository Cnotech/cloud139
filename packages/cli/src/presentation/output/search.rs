//! 搜索结果的终端列表、管道文本和结构化输出。

use crate::cli::{OutputFormat, SearchArgs};
use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::format::modified_time;
use crate::presentation::format::table::{Row, Table};
use crate::presentation::progress::transfer::Transfers;
use anyhow::Context;
use chrono::{DateTime, Utc};
use cloud139::{EntryKind, search::SearchEntry, search::SearchPage};
use serde::Serialize;

#[derive(Serialize)]
struct Page<'a> {
    path: &'a str,
    page: i32,
    page_size: i32,
    total: u64,
}

#[derive(Serialize)]
struct Entry<'a> {
    path: &'a str,
    name: &'a str,
    #[serde(rename = "type")]
    kind: &'static str,
    size: u64,
    #[serde(serialize_with = "modified_time::serialize_utc")]
    modified: Option<DateTime<Utc>>,
    #[serde(skip)]
    known_size: bool,
}

impl<'a> From<&'a SearchEntry> for Entry<'a> {
    fn from(item: &'a SearchEntry) -> Self {
        Self {
            path: &item.path,
            name: &item.name,
            kind: match item.kind {
                EntryKind::File => "file",
                EntryKind::Folder => "folder",
                _ => "unknown",
            },
            size: item.size.unwrap_or_default(),
            modified: item.modified,
            known_size: item.size.is_some(),
        }
    }
}

#[derive(Serialize)]
struct Output<'a> {
    #[serde(flatten)]
    page: Page<'a>,
    items: Vec<Entry<'a>>,
}

pub(crate) struct SearchOutput {
    pub(crate) result: SearchPage,
    pub(crate) args: SearchArgs,
}

impl Present for SearchOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        let Self { result, args } = *self;
        let output = Output {
            page: Page {
                path: &result.path,
                page: args.page,
                page_size: args.page_size,
                total: result.total,
            },
            items: result.items.iter().map(Entry::from).collect(),
        };
        if let Some(path) = &args.output {
            std::fs::write(path, serde_json::to_vec_pretty(&output)?).with_context(|| {
                format!("无法写入搜索结果 {}", cloud139::display_native_path(path))
            })?;
        }
        match console.format {
            OutputFormat::Json => console.result(&output)?,
            OutputFormat::Ndjson => {
                console.event("search_page", &output.page)?;
                for entry in &output.items {
                    console.event("search_entry", serde_json::json!({"entry":entry}))?;
                }
            }
            OutputFormat::Text => output.table(&args.keyword).print()?,
        }
        Ok(())
    }
}

impl Output<'_> {
    fn table<'a>(&'a self, keyword: &'a str) -> Table<'a> {
        Table {
            directory: None,
            keyword,
            total: self.page.total,
            pagination: Some((self.page.page, self.page.page_size)),
            items: self
                .items
                .iter()
                .map(|entry| Row {
                    name: entry.name,
                    path: entry.path,
                    folder: entry.kind == "folder",
                    size: entry.known_size.then_some(entry.size),
                    modified: entry.modified,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presentation::console::icon;
    use console::{measure_text_width as width, strip_ansi_codes};

    fn sample() -> Output<'static> {
        Output {
            page: Page {
                path: "/项目",
                page: 2,
                page_size: 2,
                total: 5,
            },
            items: vec![
                Entry {
                    path: "/项目/合同",
                    name: "合同",
                    kind: "folder",
                    size: 0,
                    known_size: false,
                    modified: None,
                },
                Entry {
                    path: "/项目/甲方/合同 A.PDF",
                    name: "合同 A.PDF",
                    kind: "file",
                    size: 8192,
                    known_size: true,
                    modified: Some("2026-11-17T16:19:40Z".parse().unwrap()),
                },
            ],
        }
    }

    fn render(data: &Output<'_>, columns: Option<usize>) -> String {
        let mut bytes = Vec::new();
        data.table("a.pdf").write_text(&mut bytes, columns).unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn search_layout_preserves_full_paths_at_every_width() {
        for columns in [48, 80, 120] {
            let text = render(&sample(), Some(columns));
            assert!(text.contains("\x1b[1;33mA.PDF"));
            let plain = strip_ansi_codes(&text);
            assert!(plain.contains("/项目/合同/"));
            assert!(plain.contains("/项目/甲方/合同 A.PDF"));
            assert!(plain.contains("第 2/3 页"));
            assert_eq!(plain.contains("修改时间 (UTC+8)"), columns >= 80);
            assert_eq!(plain.contains("2026-11-18 00:19:40"), columns >= 80);
            assert!(
                plain.lines().all(|line| width(line) == columns.min(72)),
                "{plain}"
            );
        }
        let tiny = render(&sample(), Some(20));
        assert!(!tiny.contains('╭'));
        assert!(strip_ansi_codes(&tiny).contains("/项目/甲方/合同 A.PDF"));
    }

    #[test]
    fn search_pipe_and_json_are_undecorated() {
        let data = sample();
        assert_eq!(
            render(&data, None),
            "-\t\t/项目/合同/\n8 KB\t2026-11-18 00:19:40\t/项目/甲方/合同 A.PDF\n"
        );
        let result = serde_json::to_value(&data).unwrap();
        assert_eq!(result["page_size"], 2);
        assert_eq!(
            result["items"][0],
            serde_json::json!({"name":"合同","path":"/项目/合同","type":"folder","size":0,"modified":""})
        );
        assert_eq!(result["items"][1]["size"], 8192);
        assert_eq!(result["items"][1]["modified"], "2026-11-17 16:19:40");
    }

    #[test]
    fn empty_search_distinguishes_out_of_range_page() {
        let mut data = sample();
        data.items.clear();
        data.page.page = 5;
        assert!(render(&data, Some(80)).ends_with("第 5 页为空，共 5 项\n"));
        data.page.total = 0;
        assert_eq!(
            render(&data, Some(80)),
            format!("{}未找到匹配项\n", icon("🔎 "))
        );
        assert!(render(&data, None).is_empty());
    }
}
