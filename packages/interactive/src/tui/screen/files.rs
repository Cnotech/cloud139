use super::super::app::{Listing, Row};
use super::{
    App, FG, GOLD, GRAY, Hit, Item, Page, STRONG, Screen, clipped, datetime, safe, size, width,
};
use crate::protocol::View;
use ratatui::{
    layout::Rect,
    text::{Line, Span},
};
use unicode_width::UnicodeWidthChar;

pub(super) fn icon(item: &Item) -> &'static str {
    if item.dir {
        return "📁";
    }
    match item
        .name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "txt" | "md" => "📝",
        "xlsx" | "xls" | "csv" => "📊",
        "pdf" => "📕",
        "zip" | "rar" | "7z" => "📦",
        "png" | "jpg" | "jpeg" | "heic" => "📷",
        "mp4" | "mov" => "🎬",
        _ => "📄",
    }
}

fn label(item: &Item, search: bool) -> String {
    let value = if search || !item.path.ends_with(&item.name) {
        &item.path
    } else {
        &item.name
    };
    let mut name = safe(value);
    if item.dir && !name.ends_with('/') {
        name.push('/');
    }
    name
}

impl Screen<'_, '_> {
    pub(super) fn parent_row(&mut self, area: Rect) {
        // 两个点借用勾选列，文字与下方的文件图标对齐。
        let label = if self.emoji {
            "..  上一级"
        } else {
            "上一级"
        };
        self.text(area, label, GRAY);
    }

    pub(super) fn files(&mut self, area: Rect, app: &mut App) {
        let trash = app.page == Page::Trash;
        let parent = !trash && app.has_parent();
        let focus = !app.nav && app.tools.is_none();
        let list = if trash {
            &mut app.trash
        } else {
            &mut app.files
        };
        let search = match &list.query {
            View::Search { keyword, .. } => Some(keyword.as_str()),
            _ => None,
        };
        let stride = if area.height >= 24 { 2 } else { 1 };
        let header = area.y + 2;
        let bottom = area.bottom() - 2;
        let end = if trash { bottom - 7 } else { bottom };
        let first = header + if trash { 2 } else { stride };
        let count = list.count(parent);
        let visible = (end - first).div_ceil(stride) as usize;
        list.cursor.fit(count, visible);
        let left = area.x + if trash { 3 } else { 2 };
        let right = area.right() - (left - area.x);
        let check = left + 2;
        let file = check + 4;
        let name_x = file + if self.emoji { 3 } else { 0 };
        let meta_right = right - if trash { 10 } else { 0 };
        let columns = meta_right - name_x;
        // 光标位于最后一行时向上滚动，给选中项的续行留出空间。
        if let Some(Row::Entry(item)) = list.row(list.cursor.index, parent) {
            let name = label(item, search.is_some());
            if width(&name) > columns {
                let lines = wrapped(&name, columns).len().min(usize::from(end - first)) as u16;
                let preceding = (end - first - lines) / stride;
                list.cursor.fit(count, usize::from(preceding) + 1);
            }
        }
        let longest = (list.cursor.top..count)
            .take(visible)
            .filter_map(|i| match list.row(i, parent) {
                Some(Row::Entry(item)) => Some(width(&label(item, search.is_some()))),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        // 整个视口共用列宽，长名称依次让出时间列和大小列。
        let time = longest.saturating_add(34) <= columns;
        let sized = longest.saturating_add(12) <= columns;
        let size_end = meta_right - if time { 22 } else { 0 };
        let name_width = size_end - name_x - if sized { 12 } else { 0 };
        let selected = format!("已选 {} 项", list.checked.len());
        if !trash || count > 0 {
            let column = if trash && !list.checked.is_empty() {
                &selected
            } else if search.is_some() {
                "云端路径"
            } else {
                "名称"
            };
            self.text(Rect::new(file, header, name_width, 1), column, GRAY);
            if sized {
                self.right(size_end, header, "大小", GRAY);
            }
            if time {
                self.right(
                    meta_right,
                    header,
                    if trash {
                        "删除时间 (UTC+8)"
                    } else {
                        "修改时间 (UTC+8)"
                    },
                    GRAY,
                );
            }
            if trash {
                self.right(right, header, "剩余", GRAY);
            }
        }
        if list.items.is_empty() && !list.more {
            let message = if let Some(error) = &list.error {
                format!("{error} · Enter 重试")
            } else if list.pending.is_some() {
                "正在加载…".into()
            } else if trash {
                "回收站为空".into()
            } else if search.is_some() {
                "未找到匹配项 · 按 / 重新搜索".into()
            } else {
                "目录为空 · 按 u 上传或 n 新建目录".into()
            };
            self.text(
                Rect::new(left, first + u16::from(parent) * stride, right - left, 1),
                &message,
                GRAY,
            );
        }
        let mut y = first;
        for index in list.cursor.top..count {
            if y >= end {
                break;
            }
            let current = index == list.cursor.index;
            let active = focus && current;
            let row = Rect::new(left - 1, y, right - left + 2, 1);
            self.entry(row, index, active);
            if active {
                self.text(Rect::new(left, y, 1, 1), "›", STRONG);
            }
            match list.row(index, parent) {
                Some(Row::Parent) => self.parent_row(Rect::new(check, y, 16, 1)),
                Some(Row::More) => {
                    let text = if list.pending.is_some() {
                        "正在加载…"
                    } else if list.error.is_some() {
                        "[重试加载更多]"
                    } else {
                        "[加载更多]"
                    };
                    self.text(Rect::new(check, y, 20, 1), text, STRONG);
                }
                Some(Row::Entry(item)) => {
                    let checked = list.checked.contains(&item.id);
                    let box_area = Rect::new(check, y, 3, 1);
                    self.text(
                        box_area,
                        if checked { "[x]" } else { "[ ]" },
                        if checked { STRONG } else { GRAY },
                    );
                    self.hit(box_area, Hit::Check(index));
                    if self.emoji {
                        self.text(Rect::new(file, y, 2, 1), icon(item), FG);
                    }
                    let ink = if active { FG } else { GRAY };
                    if sized {
                        self.right(size_end, y, &size(item), ink);
                    }
                    if time {
                        self.right(meta_right, y, &datetime(item.modified), ink);
                    }
                    if trash {
                        let days = item
                            .remaining_days
                            .map(|n| format!("{n} 天"))
                            .unwrap_or_else(|| "未知".into());
                        self.right(
                            right,
                            y,
                            &clipped(&days, 9),
                            if item.remaining_days.is_some_and(|n| n < 3) {
                                GOLD
                            } else {
                                ink
                            },
                        );
                    }
                    let name = label(item, search.is_some());
                    let color = if item.dir { STRONG } else { FG };
                    let line = Rect::new(name_x, y, name_width, 1);
                    if current && width(&name) > name_width {
                        for (offset, part) in wrapped(&name, name_width)
                            .into_iter()
                            .take((end - y) as usize)
                            .enumerate()
                        {
                            let line_y = row.y + offset as u16;
                            if offset > 0 {
                                self.entry(Rect { y: line_y, ..row }, index, active);
                            }
                            self.path_line(Rect { y: line_y, ..line }, part, search, color);
                            y = line_y;
                        }
                    } else {
                        self.path_line(line, &clipped(&name, name_width.into()), search, color);
                    }
                }
                None => {}
            }
            y += stride;
        }
        if trash {
            self.trash_detail(area, list);
        } else {
            self.text(Rect::new(left, bottom, 18, 1), &selected, GRAY);
            let loaded = list.items.len();
            let info = if list.page == 0 {
                String::new()
            } else if let Some(total) = list.total {
                format!("已加载 {loaded} / {total}")
            } else if list.more {
                format!("第 {} 页", list.page)
            } else {
                format!("已加载 {loaded} / {loaded}")
            };
            self.right(
                right,
                bottom,
                &clipped(&info, ((area.width - 26) / 2).into()),
                GRAY,
            );
        }
        if list.stale {
            let msg = if list.error.is_some() {
                format!(
                    "上次更新 {} · Enter 重试",
                    datetime(list.updated.map(|time| time.timestamp()))
                )
            } else {
                "正在刷新…".to_string()
            };
            self.text(Rect::new(left, area.y + 1, right - left, 1), &msg, GOLD);
        }
    }

    fn trash_detail(&mut self, area: Rect, list: &Listing) {
        let Some(Row::Entry(item)) = list.row(list.cursor.index, false) else {
            return;
        };
        let x = area.x + 3;
        let w = area.width - 6;
        let y = area.bottom() - 2;
        self.text(
            Rect::new(x, y - 7, w, 1),
            &"─".repeat(w.into()),
            super::SOFT,
        );
        self.text(Rect::new(x, y - 6, w, 1), &item.name, STRONG);
        self.text(
            Rect::new(x, y - 4, w, 1),
            &format!("大小        {}", size(item)),
            GRAY,
        );
        self.text(
            Rect::new(x, y - 2, w, 1),
            &format!("删除时间    {}", datetime(item.modified)),
            GRAY,
        );
        let hint = if list.checked.is_empty() {
            "到期后永久删除"
        } else {
            "操作将应用于勾选项    Esc 取消勾选"
        };
        self.text(Rect::new(x, y, w - 25, 1), hint, GRAY);
        self.right(area.right() - 3, y, "Space 勾选   Enter 详情", GRAY);
    }
    fn path_line(
        &mut self,
        area: Rect,
        text: &str,
        search: Option<&str>,
        color: ratatui::style::Color,
    ) {
        let Some(keyword) = search.filter(|value| !value.is_empty()) else {
            self.line(area, Line::styled(text, self.style(color)));
            return;
        };
        let searchable = text.to_ascii_lowercase();
        let keyword = keyword.to_ascii_lowercase();
        let mut spans = Vec::new();
        let mut last = 0;
        for (at, value) in searchable.match_indices(&keyword) {
            spans.push(Span::styled(&text[last..at], self.style(color)));
            let ink = self
                .style(GOLD)
                .add_modifier(ratatui::style::Modifier::UNDERLINED);
            spans.push(Span::styled(&text[at..at + value.len()], ink));
            last = at + value.len();
        }
        spans.push(Span::styled(&text[last..], self.style(color)));
        self.line(area, Line::from(spans));
    }
}
pub(super) fn wrapped(value: &str, columns: u16) -> Vec<&str> {
    if columns < 2 {
        return vec![value];
    }
    let mut start = 0;
    let mut used = 0;
    let mut lines = Vec::new();
    for (index, ch) in value.char_indices() {
        let columns_used = ch.width().unwrap_or(0) as u16;
        if used + columns_used > columns {
            lines.push(&value[start..index]);
            start = index;
            used = 0;
        }
        used += columns_used;
    }
    lines.push(&value[start..]);
    lines
}
