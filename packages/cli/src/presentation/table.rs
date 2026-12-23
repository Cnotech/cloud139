//! 目录列表和搜索共用的文本布局。管道输出完整路径，终端优先保留名称。
use super::console::{format_size, icon, stdout_text, visible};
use super::modified_time;
use chrono::{DateTime, Utc};
use console::measure_text_width as width;
use std::io::{self, Write};

pub(super) struct Row<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub folder: bool,
    pub size: Option<u64>,
    pub modified: Option<DateTime<Utc>>,
}

pub(super) struct Table<'a> {
    pub directory: Option<&'a str>,
    pub keyword: &'a str,
    pub total: u64,
    pub pagination: Option<(i32, i32)>,
    pub items: Vec<Row<'a>>,
}

impl Table<'_> {
    pub(super) fn print(&self) -> io::Result<()> {
        stdout_text(|out, columns| self.write_text(out, columns))
    }
}

impl Row<'_> {
    fn icon(&self) -> &'static str {
        if self.folder {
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
        if self.folder {
            return "-".into();
        }
        self.size.map(format_size).unwrap_or_else(|| "?".into())
    }

    fn suffix(&self) -> &'static str {
        if self.folder { "/" } else { "" }
    }

    fn styled_path(&self, keyword: &str) -> String {
        let parent = visible(self.path.strip_suffix(self.name).unwrap_or_default());
        let name = visible(self.name);
        let color = if self.folder { "\x1b[34m" } else { "" };
        let mut text = format!("\x1b[90m{parent}\x1b[0m{color}");
        // ASCII 大小写转换不改变 UTF-8 字节位置，切片仍使用原始名称。
        if keyword.is_empty() {
            return format!("{text}{name}{}\x1b[0m", self.suffix());
        }
        let mut start = 0;
        for (offset, matched) in name
            .to_ascii_lowercase()
            .match_indices(&keyword.to_ascii_lowercase())
        {
            text.push_str(&name[start..offset]);
            text.push_str("\x1b[1;33m");
            start = offset + matched.len();
            text.push_str(&name[offset..start]);
            text.push_str("\x1b[0m");
            text.push_str(color);
        }
        text.push_str(&name[start..]);
        text.push_str(self.suffix());
        text.push_str("\x1b[0m");
        text
    }
}

impl Table<'_> {
    pub(super) fn write_text(&self, out: &mut dyn Write, columns: Option<usize>) -> io::Result<()> {
        let Some(columns) = columns else {
            let prefix = self
                .directory
                .map(|dir| format!("{}/", visible(dir.trim_end_matches('/'))))
                .unwrap_or_default();
            for entry in &self.items {
                writeln!(
                    out,
                    "{}\t{}\t{prefix}{}{}",
                    entry.size_text(),
                    modified_time::text(entry.modified),
                    visible(entry.path),
                    entry.suffix()
                )?;
            }
            return Ok(());
        };
        let search_icon = icon("🔎 ");
        let (label, heading) = match self.directory {
            Some(dir) => (format!("{}{}", icon("📂 "), visible(dir)), "名称"),
            None => (format!("{search_icon}搜索结果"), "云端路径"),
        };
        if self.items.is_empty() {
            return match (self.total, self.directory) {
                (0, None) => writeln!(out, "{search_icon}未找到匹配项"),
                (0, Some(_)) => writeln!(out, "{label} · 目录为空"),
                (total, _) => writeln!(
                    out,
                    "{label} · 第 {} 页为空，共 {total} 项",
                    self.pagination.map_or(1, |(page, _)| page)
                ),
            };
        }
        let mut title = format!("{label} · {} 项", self.total);
        if let Some((page, size)) = self.pagination {
            let pages = self.total.div_ceil(size as u64);
            if pages > 1 {
                title.push_str(&format!(" · 第 {page}/{pages} 页"));
            }
        }
        // 整页共用列宽。先收起次要列，超长路径交给终端自然换行。
        let sizes: Vec<_> = self.items.iter().map(Row::size_text).collect();
        let size_width = sizes
            .iter()
            .map(String::len)
            .max()
            .unwrap_or(0)
            .max(width("大小"));
        let path_width = self
            .items
            .iter()
            .map(|e| width(&visible(e.path)) + e.suffix().len())
            .max()
            .unwrap_or(0)
            .max(width(heading));
        let min_width = 4 + width(icon("   ")) + path_width;
        let with_size = min_width + size_width + 3;
        let with_time = with_size + 19 + 3;
        let show_size = columns >= with_size;
        let show_time = columns >= with_time;
        let frame = with_time.max(72).max(width(&title) + 5).min(columns);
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
            if !icon.is_empty() {
                line.push_str(icon);
                line.push(' ');
            }
            line.push_str(path);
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
            row("大小", modified_time::HEADER, icon("  "), heading)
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
                    icon(item.icon()),
                    &item.styled_path(self.keyword)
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

    #[test]
    fn directory_layout_handles_pages_controls_and_empty_results() {
        let mut table = Table {
            directory: Some("/项目"),
            keyword: "",
            total: 5,
            pagination: Some((2, 2)),
            items: ["项目归档文件 A.txt", "a\tb\n\u{1b}"]
                .into_iter()
                .map(|name| Row {
                    name,
                    path: name,
                    folder: false,
                    size: Some(0),
                    modified: None,
                })
                .collect(),
        };
        for columns in [48, 80, 120] {
            let mut out = Vec::new();
            table.write_text(&mut out, Some(columns)).unwrap();
            let text = String::from_utf8(out).unwrap();
            assert!(text.contains("/项目 · 5 项 · 第 2/3 页"));
            assert!(text.contains("0 B") && text.contains("项目归档文件 A.txt"));
            assert!(text.contains(r"a\tb\n\u{1b}"));
            assert!(
                text.lines().all(|line| width(line) == columns.min(72)),
                "{text}"
            );
            assert_eq!(text.contains(modified_time::HEADER), columns >= 80);
        }
        let mut out = Vec::new();
        table.write_text(&mut out, None).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "0 B\t\t/项目/项目归档文件 A.txt\n0 B\t\t/项目/a\\tb\\n\\u{1b}\n"
        );
        table.items.clear();
        table.total = 0;
        let mut out = Vec::new();
        table.write_text(&mut out, Some(48)).unwrap();
        assert!(
            String::from_utf8(out)
                .unwrap()
                .ends_with("/项目 · 目录为空\n")
        );
    }
}
