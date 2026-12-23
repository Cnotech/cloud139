//! 搜索结果的终端列表、管道文本和结构化输出。

use super::console::Console;
use super::modified_time;
use crate::cli::{OutputFormat, SearchArgs};
use anyhow::Context;
use chrono::{DateTime, Utc};
use cloud139::{EntryKind, SearchItem, SearchPage};
use console::{Term, measure_text_width as width};
use serde::Serialize;
use std::io::{self, IsTerminal, Write};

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

impl<'a> From<&'a SearchItem> for Entry<'a> {
    fn from(item: &'a SearchItem) -> Self {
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

pub(crate) fn present(
    result: &SearchPage,
    args: &SearchArgs,
    console: Console,
) -> anyhow::Result<()> {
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
        std::fs::write(path, serde_json::to_vec_pretty(&output)?)
            .with_context(|| format!("无法写入搜索结果 {}", path.display()))?;
    }
    match console.format {
        OutputFormat::Json => console.result(&output)?,
        OutputFormat::Ndjson => {
            console.event("search_page", &output.page)?;
            for entry in &output.items {
                console.event("search_entry", serde_json::json!({"entry":entry}))?;
            }
        }
        OutputFormat::Text => {
            let stdout = io::stdout();
            let columns = stdout
                .is_terminal()
                .then(|| usize::from(Term::stdout().size().1));
            let mut writer = anstream::AutoStream::auto(stdout.lock());
            if let Err(err) = output.write_text(&mut writer, columns, &args.keyword)
                && err.kind() != io::ErrorKind::BrokenPipe
            {
                return Err(err.into());
            }
        }
    }
    Ok(())
}

impl Entry<'_> {
    fn icon(&self) -> &'static str {
        if self.kind == "folder" {
            return "📁";
        }
        match self
            .name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .as_deref()
        {
            Some("zip" | "rar" | "7z" | "gz" | "tar") => "📦",
            Some("doc" | "docx" | "txt" | "md") => "📝",
            Some("mp4" | "mov" | "mkv" | "avi") => "🎬",
            Some("jpg" | "jpeg" | "png" | "gif" | "webp") => "📷",
            Some("mp3" | "wav" | "flac") => "🎵",
            _ => "📄",
        }
    }

    fn size_text(&self) -> String {
        if self.kind == "folder" {
            return "-".into();
        }
        if !self.known_size {
            return "?".into();
        }
        let mut value = self.size as f64;
        for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] {
            if value < 1024.0 {
                return format!("{} {unit}", format!("{value:.1}").trim_end_matches(".0"));
            }
            value /= 1024.0;
        }
        format!("{value:.1} EiB")
    }

    fn suffix(&self) -> &'static str {
        if self.kind == "folder" { "/" } else { "" }
    }

    fn styled_path(&self, keyword: &str) -> String {
        let parent = self.path.strip_suffix(self.name).unwrap_or_default();
        let color = if self.kind == "folder" {
            "\x1b[34m"
        } else {
            ""
        };
        let mut text = format!("\x1b[90m{parent}\x1b[0m{color}");
        // ASCII 大小写转换不改变 UTF-8 字节位置，切片仍使用原始名称。
        let mut start = 0;
        for (offset, matched) in self
            .name
            .to_ascii_lowercase()
            .match_indices(&keyword.to_ascii_lowercase())
        {
            text.push_str(&self.name[start..offset]);
            text.push_str("\x1b[1;33m");
            start = offset + matched.len();
            text.push_str(&self.name[offset..start]);
            text.push_str("\x1b[0m");
            text.push_str(color);
        }
        text.push_str(&self.name[start..]);
        text.push_str(self.suffix());
        text.push_str("\x1b[0m");
        text
    }
}

impl Output<'_> {
    fn write_text(
        &self,
        out: &mut impl Write,
        columns: Option<usize>,
        keyword: &str,
    ) -> io::Result<()> {
        let Some(columns) = columns else {
            for entry in &self.items {
                writeln!(
                    out,
                    "{}\t{}\t{}{}",
                    entry.size_text(),
                    modified_time::text(entry.modified),
                    entry.path,
                    entry.suffix()
                )?;
            }
            return Ok(());
        };
        let page = &self.page;
        if self.items.is_empty() {
            return if page.total == 0 {
                writeln!(out, "未找到匹配项")
            } else {
                writeln!(out, "第 {} 页为空，共 {} 项", page.page, page.total)
            };
        }
        let mut title = format!("🔎 搜索结果 · {} 项", page.total);
        let pages = page.total.div_ceil(page.page_size as u64);
        if pages > 1 {
            title.push_str(&format!(" · 第 {}/{pages} 页", page.page));
        }
        // 整页共用列宽。先收起次要列，超长路径交给终端自然换行。
        let sizes: Vec<_> = self.items.iter().map(Entry::size_text).collect();
        let size_width = sizes
            .iter()
            .map(String::len)
            .max()
            .unwrap_or(0)
            .max(width("大小"));
        let path_width = self
            .items
            .iter()
            .map(|e| width(e.path) + e.suffix().len())
            .max()
            .unwrap_or(0)
            .max(width("云端路径"));
        let min_width = 4 + 3 + path_width;
        let with_size = min_width + size_width + 3;
        let with_time = with_size + 19 + 3;
        let show_size = columns >= with_size;
        let show_time = columns >= with_time;
        let frame = with_time.max(72).min(columns);
        let boxed = frame >= min_width && frame >= width(&title) + 5;
        if boxed {
            writeln!(
                out,
                "\x1b[90m╭─\x1b[0m \x1b[1m{title}\x1b[0m \x1b[90m{}╮\x1b[0m",
                "─".repeat(frame - width(&title) - 5)
            )?;
        } else {
            writeln!(out, "{title}")?;
        }
        let row = |size: &str, time: &str, icon: &str, path: &str| -> String {
            let mut line = String::new();
            if show_size {
                line.push_str(&" ".repeat(size_width - width(size)));
                line.push_str(size);
                line.push_str("   ");
            }
            if show_time {
                line.push_str(&format!(
                    "\x1b[90m{time}\x1b[0m{}",
                    " ".repeat(22 - width(time))
                ));
            }
            line.push_str(&format!("{icon} {path}"));
            if boxed {
                let padding = " ".repeat((frame - 4).saturating_sub(width(&line)));
                format!("\x1b[90m│\x1b[0m {line}{padding} \x1b[90m│\x1b[0m")
            } else {
                line
            }
        };
        writeln!(
            out,
            "{}",
            row("大小", modified_time::HEADER, "  ", "云端路径")
        )?;
        if boxed {
            writeln!(out, "\x1b[90m├{}┤\x1b[0m", "─".repeat(frame - 2))?;
        }
        for (item, size) in self.items.iter().zip(sizes) {
            writeln!(
                out,
                "{}",
                row(
                    &size,
                    &modified_time::text(item.modified),
                    item.icon(),
                    &item.styled_path(keyword)
                )
            )?;
        }
        if boxed {
            writeln!(out, "\x1b[90m╰{}╯\x1b[0m", "─".repeat(frame - 2))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use console::strip_ansi_codes;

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
        data.write_text(&mut bytes, columns, "a.pdf").unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn search_layout_preserves_full_paths_at_every_width() {
        for columns in [48, 80, 120] {
            let text = render(&sample(), Some(columns));
            assert!(text.contains("\x1b[1;33mA.PDF"));
            let plain = strip_ansi_codes(&text);
            assert!(plain.contains("📁 /项目/合同/"));
            assert!(plain.contains("📄 /项目/甲方/合同 A.PDF"));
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
            "-\t\t/项目/合同/\n8 KiB\t2026-11-18 00:19:40\t/项目/甲方/合同 A.PDF\n"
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
        assert_eq!(render(&data, Some(80)), "第 5 页为空，共 5 项\n");
        data.page.total = 0;
        assert_eq!(render(&data, Some(80)), "未找到匹配项\n");
        assert!(render(&data, None).is_empty());
    }
}
