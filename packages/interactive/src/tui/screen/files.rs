use super::super::app::Row;
use super::{
    App, FG, GOLD, GRAY, Hit, Item, Page, STRONG, Screen, clipped, datetime, safe, size, width,
};
use crate::protocol::View;
use cloud139::list::ListOrder;
use ratatui::{
    layout::Rect,
    text::{Line, Span},
};
use unicode_width::UnicodeWidthChar;

pub(super) fn icon(item: &Item) -> &'static str {
    if item.dir {
        return "📁";
    }
    file_icon(&item.name)
}

pub(super) fn file_icon(name: &str) -> &'static str {
    match name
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

pub(super) fn label(item: &Item, search: bool) -> String {
    let value = if !item.path.is_empty() && (search || !item.path.ends_with(&item.name)) {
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

#[derive(Clone, Copy)]
pub(super) struct FileRow {
    area: Rect,
    index: usize,
    active: bool,
}

impl Screen<'_, '_> {
    fn sort_headers(&mut self, area: Rect, right: u16, time: bool, order: ListOrder) {
        use ListOrder::*;
        let (name, next_name) = match order {
            NameAsc => ("名称 ↑", NameDesc),
            NameDesc => ("名称 ↓", NameAsc),
            _ => ("名称", NameAsc),
        };
        let name_area = Rect {
            width: width(name),
            ..area
        };
        self.text(
            name_area,
            name,
            if matches!(order, NameAsc | NameDesc) {
                STRONG
            } else {
                GRAY
            },
        );
        self.hit(name_area, Hit::Sort(next_name));
        let (modified, next_time) = match (order, time) {
            (ModifiedAsc, true) => ("修改时间 ↑ (UTC+8)", ModifiedDesc),
            (ModifiedDesc, true) => ("修改时间 ↓ (UTC+8)", ModifiedAsc),
            (ModifiedAsc, false) => ("按修改时间 ↑", ModifiedDesc),
            (ModifiedDesc, false) => ("按修改时间 ↓", ModifiedAsc),
            (_, true) => ("修改时间 (UTC+8)", ModifiedDesc),
            (_, false) => return,
        };
        let end = if time { right } else { area.right() };
        self.right(
            end,
            area.y,
            modified,
            if matches!(order, ModifiedAsc | ModifiedDesc) {
                STRONG
            } else {
                GRAY
            },
        );
        let w = width(modified);
        self.hit(Rect::new(end - w, area.y, w, 1), Hit::Sort(next_time));
    }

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
        let sortable = app.can_sort();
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
        let stride = 1 + self.row_gap;
        let header = area.y + 2;
        let bottom = area.bottom() - 2;
        let end = bottom + 1;
        let first = header + stride;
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
        if !list.items.is_empty() {
            if sortable {
                self.sort_headers(
                    Rect::new(file, header, name_width, 1),
                    meta_right,
                    time,
                    list.order,
                );
            } else {
                let column = if search.is_some() {
                    "云端路径"
                } else {
                    "名称"
                };
                self.text(Rect::new(file, header, name_width, 1), column, GRAY);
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
            }
            if sized {
                self.right(size_end, header, "大小", GRAY);
            }
            if trash {
                self.right(right, header, "剩余", GRAY);
            }
        }
        if list.items.is_empty() && !list.more {
            let message = if let Some(error) = &list.error
                && !list.stale
            {
                error.clone()
            } else if !list.stale && list.pending.is_some() {
                if search.is_some() {
                    "正在搜索…".into()
                } else {
                    "正在加载…".into()
                }
            } else if trash {
                "回收站为空".into()
            } else if search.is_some() {
                "未找到匹配项".into()
            } else {
                "目录为空".into()
            };
            self.center(
                Rect::new(left, first, right - left, end - first),
                &clipped(&message, (right - left).into()),
                if !list.stale && list.error.is_some() {
                    super::RED
                } else {
                    GRAY
                },
            );
        }
        let mut y = first;
        for index in list.cursor.top..count {
            if y >= end {
                break;
            }
            let current = index == list.cursor.index;
            let active = focus && current;
            let row = self.file_row(Rect::new(left - 1, y, right - left + 2, 1), index, active);
            match list.row(index, parent) {
                Some(Row::Parent) => self.parent_row(Rect::new(check, y, 16, 1)),
                Some(Row::More) => {
                    self.more_row(Rect::new(check, y, right - check, 1), list);
                }
                Some(Row::Entry(item)) => {
                    let checked = list.checked.contains(&item.id);
                    self.file_prefix(row, checked, icon(item));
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
                            .map(|n| {
                                if n < 3 {
                                    format!("! {n} 天")
                                } else {
                                    format!("{n} 天")
                                }
                            })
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
                    y = self.file_name(
                        row,
                        Rect::new(name_x, y, name_width, if current { end - y } else { 1 }),
                        &name,
                        search,
                        color,
                    );
                }
                None => {}
            }
            y += stride;
        }
    }

    pub(super) fn file_row(&mut self, area: Rect, index: usize, active: bool) -> FileRow {
        self.entry(area, index, active);
        if active {
            self.text(Rect::new(area.x + 1, area.y, 1, 1), "›", STRONG);
        }
        FileRow {
            area,
            index,
            active,
        }
    }

    pub(super) fn file_prefix(&mut self, entry: FileRow, checked: bool, icon: &str) {
        let FileRow {
            area: row, index, ..
        } = entry;
        let tick = Rect::new(row.x + 3, row.y, 3, 1);
        self.text(
            tick,
            if checked { "[x]" } else { "[ ]" },
            if checked { STRONG } else { GRAY },
        );
        self.hit(tick, Hit::Check(index));
        if self.emoji {
            self.text(Rect::new(tick.x + 4, row.y, 2, 1), icon, FG);
        }
    }

    pub(super) fn file_name(
        &mut self,
        entry: FileRow,
        area: Rect,
        name: &str,
        search: Option<&str>,
        color: ratatui::style::Color,
    ) -> u16 {
        let FileRow {
            area: row,
            index,
            active,
        } = entry;
        let mut line = Rect { height: 1, ..area };
        if area.height > 1 && width(name) > area.width {
            for (offset, part) in wrapped(name, area.width)
                .into_iter()
                .take(area.height.into())
                .enumerate()
            {
                line.y = row.y + offset as u16;
                if offset > 0 {
                    self.entry(Rect { y: line.y, ..row }, index, active);
                }
                self.path_line(line, part, search, color);
            }
        } else {
            self.path_line(line, &clipped(name, area.width.into()), search, color);
        }
        line.y
    }

    pub(super) fn more_row(&mut self, area: Rect, list: &super::super::app::Listing) {
        if !list.stale && list.pending.is_some() {
            self.text(area, "正在加载…", GRAY);
        } else if !list.stale
            && let Some(error) = &list.error
        {
            self.text(area, &format!("[重试加载更多]  {error}"), super::RED);
        }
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
