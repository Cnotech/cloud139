use super::{
    App, FG, GOLD, GRAY, Hit, Page, Screen, bytes, clipped, datetime, safe, size, status, width,
};
use crate::protocol::{Status, Task, View};
use crossterm::event::KeyCode;
use ratatui::{
    layout::Rect,
    text::{Line, Span},
};
use unicode_width::UnicodeWidthChar;

use super::super::app::{Listing, Row};

impl Screen<'_, '_> {
    pub(super) fn main(&mut self, area: Rect, app: &mut App) {
        self.border(area, app.page.title(), !app.nav);
        let body = Rect::new(area.x + 2, area.y + 1, area.width - 4, area.height - 2);
        self.hit(body, Hit::Body);
        self.toolbar(body, app);
        let contents = Rect::new(body.x, body.y + 2, body.width, body.height - 2);
        match app.page {
            Page::Files => self.files(contents, app, false),
            Page::Trash => self.files(contents, app, true),
            Page::Transfers => self.transfers(contents, app),
            Page::Sync => self.rules(contents, app),
            Page::Settings => self.settings(contents, app),
        }
    }

    fn toolbar(&mut self, area: Rect, app: &App) {
        let mut x = area.x;
        for (index, (code, text)) in app.toolbar().into_iter().enumerate() {
            let label = format!("{code} {text}");
            if area.right().saturating_sub(x) < width(&label) {
                break;
            }
            let used = self.button(
                Rect::new(x, area.y, area.right() - x, 1),
                &label,
                Hit::Key(KeyCode::Char(code)),
                app.tools == Some(index),
            );
            x += used + 2;
        }
    }

    fn files(&mut self, area: Rect, app: &mut App, trash: bool) {
        let parent = !trash && app.has_parent();
        let listing = if trash {
            &mut app.trash
        } else {
            &mut app.files
        };
        let caption = match &listing.query {
            View::Search { path, keyword } => format!(
                "搜索「{keyword}」 · {}",
                if path == "/" { "全盘" } else { path }
            ),
            View::Trash => "回收站项目".into(),
            _ => listing.path.clone(),
        };
        let loaded = listing.items.len();
        let selected = listing.checked.len();
        let count = if let Some(total) = listing.total {
            format!("{loaded}/{total} 项")
        } else if listing.more {
            format!("已加载 {loaded} 项")
        } else {
            format!("{loaded} 项")
        };
        let count = if listing.stale && listing.error.is_some() {
            format!(
                "上次更新 {} · Enter 重试",
                datetime(listing.updated.map(|time| time.timestamp()))
            )
        } else if listing.stale {
            format!("{count} · 正在刷新")
        } else {
            count
        };
        let suffix = if selected == 0 {
            count
        } else {
            format!("{count} · 已选 {selected}")
        };
        let space = area.width.saturating_sub(width(&suffix) + 2);
        self.text(Rect::new(area.x, area.y, space, 1), &caption, FG);
        self.text(
            Rect::new(
                area.right().saturating_sub(width(&suffix)),
                area.y,
                width(&suffix),
                1,
            ),
            &suffix,
            GRAY,
        );
        let columns = if trash {
            "   剩余    大小   修改时间 (UTC+8)   原路径"
        } else {
            "     大小   修改时间 (UTC+8)   云端路径"
        };
        self.text(Rect::new(area.x, area.y + 1, area.width, 1), columns, GRAY);
        let rows = Rect::new(area.x, area.y + 2, area.width, area.height - 2);
        self.list_rows(rows, listing, parent, trash);
    }

    fn list_rows(&mut self, area: Rect, listing: &mut Listing, parent: bool, trash: bool) {
        let count = listing.count(parent);
        let visible = area.height as usize;
        listing.cursor.fit(count, visible.saturating_sub(1));
        if count == 0 {
            let message = if let Some(error) = &listing.error {
                format!("{error} · Enter 重试")
            } else if listing.pending.is_some() {
                "正在加载…".into()
            } else {
                "没有项目".into()
            };
            self.text(area, &message, GRAY);
            return;
        }
        let mut y = area.y;
        // 当前项之前的过长路径仍限制为一行，确保光标行在可见范围内。
        for index in listing.cursor.top..count {
            if y >= area.bottom() {
                break;
            }
            let row = Rect::new(area.x, y, area.width, 1);
            let focused = index == listing.cursor.index;
            if focused {
                self.highlight(row);
            }
            self.hit(row, Hit::Row(index));
            match listing.row(index, parent) {
                Some(Row::Parent) => self.text(row, "  ⮌ 上一级", GRAY),
                Some(Row::More) => {
                    let label = if listing.pending.is_some() {
                        "正在加载…"
                    } else if listing.error.is_some() {
                        "重试加载更多"
                    } else {
                        "加载更多"
                    };
                    self.text(row, &format!("  {label}"), GOLD);
                }
                Some(Row::Entry(item)) => {
                    let selected = listing.checked.contains(&item.id);
                    let mark = if selected { "[×]" } else { "[ ]" };
                    self.text(
                        Rect::new(area.x, y, 3, 1),
                        mark,
                        if selected { GOLD } else { GRAY },
                    );
                    self.hit(Rect::new(area.x, y, 3, 1), Hit::Check(index));
                    let directory = if item.dir && !item.path.ends_with('/') {
                        "/"
                    } else {
                        ""
                    };
                    let icon = if self.emoji && item.dir { "📁 " } else { "" };
                    let path = safe(&format!("{icon}{}{directory}", item.path));
                    let prefix = if trash {
                        let days = item
                            .remaining_days
                            .map(|value| format!("{value} 天"))
                            .unwrap_or_else(|| "?".into());
                        format!(
                            " {days:>5}  {:>8}  {:19}  ",
                            size(item),
                            datetime(item.modified)
                        )
                    } else {
                        format!(" {:>8}  {:19}  ", size(item), datetime(item.modified))
                    };
                    let compact = format!(" {:>8}  ", size(item));
                    let gap = area.width.saturating_sub(3);
                    let prefix = if width(&path).saturating_add(width(&prefix)) <= gap {
                        &prefix
                    } else if width(&path).saturating_add(width(&compact)) <= gap {
                        &compact
                    } else {
                        " "
                    };
                    let prefix_width = width(prefix);
                    self.text(Rect::new(area.x + 3, y, prefix_width, 1), prefix, GRAY);
                    let x = area.x + 3 + prefix_width;
                    let path_width = area.right().saturating_sub(x);
                    let search = match &listing.query {
                        View::Search { keyword, .. } => Some(keyword.as_str()),
                        _ => None,
                    };
                    if focused && width(&path) > path_width {
                        let parts = wrapped(&path, path_width);
                        let room = area.bottom() - y;
                        let occupied = (parts.len() as u16).min(room);
                        for (offset, part) in parts.into_iter().take(room as usize).enumerate() {
                            let line = Rect::new(x, y + offset as u16, path_width, 1);
                            if offset > 0 {
                                self.highlight(Rect::new(area.x, line.y, area.width, 1));
                                self.hit(Rect::new(area.x, line.y, area.width, 1), Hit::Row(index));
                            }
                            self.path_line(line, part, search);
                        }
                        y += occupied.saturating_sub(1);
                    } else {
                        self.path_line(
                            Rect::new(x, y, path_width, 1),
                            &clipped(&path, path_width as usize),
                            search,
                        );
                    }
                }
                None => {}
            }
            y += 1;
        }
    }

    fn path_line(&mut self, area: Rect, text: &str, search: Option<&str>) {
        let Some(keyword) = search.filter(|value| !value.is_empty()) else {
            self.line(area, Line::styled(text, self.style(FG)));
            return;
        };
        let searchable = text.to_ascii_lowercase();
        let keyword = keyword.to_ascii_lowercase();
        let mut spans = Vec::new();
        let mut last = 0;
        for (at, value) in searchable.match_indices(&keyword) {
            spans.push(Span::styled(&text[last..at], self.style(FG)));
            let ink = self
                .style(GOLD)
                .add_modifier(ratatui::style::Modifier::UNDERLINED);
            spans.push(Span::styled(&text[at..at + value.len()], ink));
            last = at + value.len();
        }
        spans.push(Span::styled(&text[last..], self.style(FG)));
        self.line(area, Line::from(spans));
    }

    fn transfers(&mut self, area: Rect, app: &mut App) {
        let label = format!(
            "筛选：{}{}",
            app.filter.label(),
            if app.transfer_scope.is_some() {
                " · 当前批次"
            } else if app.rule_scope.is_some() {
                " · 规则轮次"
            } else {
                ""
            }
        );
        let label = if app.totals.more || app.totals.page > 0 {
            format!(
                "{label} · 第 {} 页  [ 上页  ] 下页",
                u64::from(app.totals.page) + 1
            )
        } else {
            label
        };
        self.text(area, &label, GRAY);
        self.text(
            Rect::new(area.x, area.bottom() - 1, area.width, 1),
            &format!("并行任务数 {}", app.limit),
            GRAY,
        );
        let capacity = (area.height.saturating_sub(2) / 3) as usize;
        let count = app.filtered_tasks().count();
        app.transfer.fit(count, capacity.max(1));
        if count == 0 {
            self.text(
                Rect::new(area.x, area.y + 2, area.width, 1),
                "没有传输任务",
                GRAY,
            );
            return;
        }
        let mut y = area.y + 1;
        let mut group = None;
        for (index, task) in app
            .filtered_tasks()
            .enumerate()
            .skip(app.transfer.top)
            .take(capacity)
        {
            let section = match task.status {
                Status::Running => "传输中",
                Status::Waiting => "排队",
                Status::Paused => "暂停",
                Status::Unknown | Status::Failed => "待处理",
                _ => "历史",
            };
            if group != Some(section) {
                self.text(Rect::new(area.x, y, area.width, 1), section, GRAY);
                group = Some(section);
                y += 1;
            }
            let row = Rect::new(area.x, y, area.width, 2);
            if index == app.transfer.index {
                self.highlight(row);
            }
            self.hit(row, Hit::Row(index));
            let direction = match task.op {
                crate::protocol::Operation::Upload => "↑ ",
                crate::protocol::Operation::Download => "↓ ",
                _ => "",
            };
            let label = format!("[{}] {direction}{}", status(task.status), task.name);
            let color = if matches!(task.status, Status::Unknown | Status::Failed) {
                GOLD
            } else {
                FG
            };
            self.text(row, &label, color);
            self.progress(
                Rect::new(area.x + 2, y + 1, area.width - 2, 1),
                task,
                app.rates.speed(task),
            );
            y += 2;
        }
    }

    fn progress(&mut self, area: Rect, task: &Task, speed: Option<u64>) {
        let rate = speed.filter(|rate| *rate > 0);
        let speed = rate
            .map(|rate| format!(" · {}/s", bytes(rate)))
            .unwrap_or_default();
        let Some(total) = task.total.filter(|total| *total > 0) else {
            self.text(
                area,
                &format!("{}{}  {}", bytes(task.bytes), speed, task.detail),
                GRAY,
            );
            return;
        };
        let fraction = (task.bytes as f64 / total as f64).min(1.0);
        let eta = rate
            .filter(|_| task.bytes < total)
            .map(|rate| {
                let seconds = (total - task.bytes).div_ceil(rate);
                format!(" · 剩余 {seconds}s")
            })
            .unwrap_or_default();
        let suffix = format!(
            " {:>3}% · {}/{}{speed}{eta}",
            (fraction * 100.0).floor() as u8,
            bytes(task.bytes),
            bytes(total)
        );
        let cells = area.width.saturating_sub(width(&suffix) + 2).min(30) as usize;
        let filled = (fraction * cells as f64).round() as usize;
        let head = usize::from(filled > 0 && filled < cells && fraction < 1.0);
        let line = Line::from(vec![
            Span::styled(
                format!("[{}{}", "=".repeat(filled - head), ">".repeat(head)),
                self.style(FG),
            ),
            Span::styled("-".repeat(cells - filled), self.style(GRAY)),
            Span::styled(format!("]{suffix}"), self.style(GRAY)),
        ]);
        self.line(area, line);
    }

    fn rules(&mut self, area: Rect, app: &mut App) {
        let capacity = (area.height / 2) as usize;
        app.sync.fit(app.rules.len(), capacity);
        if app.rules.is_empty() {
            self.text(area, "没有同步规则", GRAY);
            return;
        }
        for (offset, rule) in app
            .rules
            .iter()
            .skip(app.sync.top)
            .take(capacity)
            .enumerate()
        {
            let index = app.sync.top + offset;
            let row = Rect::new(area.x, area.y + 2 * offset as u16, area.width, 2);
            if index == app.sync.index {
                self.highlight(row);
            }
            self.hit(row, Hit::Row(index));
            let state = if rule.paused { "已暂停" } else { "启用" };
            let direction = if rule.spec.upload {
                "本机 → 云端"
            } else {
                "云端 → 本机"
            };
            self.text(
                row,
                &format!(
                    "[{state}] {}  {direction}  每 {} 分钟",
                    rule.spec.name, rule.spec.interval_minutes
                ),
                FG,
            );
            let detail = if rule.detail.is_empty() {
                format!("{}  ↔  {}", rule.spec.local, rule.spec.cloud)
            } else {
                rule.detail.clone()
            };
            self.text(
                Rect::new(row.x + 2, row.y + 1, row.width - 2, 1),
                &detail,
                GRAY,
            );
        }
    }

    fn settings(&mut self, area: Rect, app: &App) {
        let download = if app.download.is_empty() {
            "服务主机默认目录"
        } else {
            &app.download
        };
        for (index, label) in [
            format!("并行任务数   {}  （1–16）", app.limit),
            format!("下载目录     {download}"),
            format!("颜色         {}", if app.color { "开启" } else { "关闭" }),
            format!("图标         {}", if app.emoji { "开启" } else { "关闭" }),
        ]
        .into_iter()
        .enumerate()
        {
            let row = Rect::new(area.x, area.y + 2 * index as u16, area.width, 1);
            if index == app.settings.index {
                self.highlight(row);
            }
            self.text(row, &label, FG);
            self.hit(row, Hit::Row(index));
        }
        self.text(
            Rect::new(area.x, area.bottom() - 1, area.width, 1),
            "Enter 修改 · + / - 调整并行任务数",
            GRAY,
        );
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
