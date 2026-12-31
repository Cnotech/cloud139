use super::{App, FG, GOLD, GRAY, Hit, Page, SOFT, STRONG, Screen, clipped, safe, width};
use crate::protocol::View;
use crossterm::event::KeyCode;
use ratatui::{
    layout::Rect,
    widgets::{Block, BorderType},
};

// 长路径保留末级目录，避免同一父目录下的规则显示成相同的前缀。
fn rule_path(value: &str, room: u16) -> String {
    if width(value) <= room {
        return value.to_owned();
    }
    let prefix = if value.starts_with("cloud:/") {
        "cloud:/"
    } else {
        ""
    };
    format!(
        "{prefix}…{}",
        super::form::tail(value, room.saturating_sub(width(prefix) + 1))
    )
}

impl Screen<'_, '_> {
    pub(super) fn main(&mut self, area: Rect, app: &mut App) {
        self.border(area, "", true);
        self.hit(area, Hit::Body);
        let right = area.right() - 2;
        let (title, count) = match app.page {
            Page::Files | Page::Trash => {
                let list = if app.page == Page::Trash {
                    &app.trash
                } else {
                    &app.files
                };
                let title = match &list.query {
                    View::Search { keyword, path } => format!(
                        "搜索「{keyword}」 · {}",
                        if path == "/" { "全盘" } else { path }
                    ),
                    View::Trash => "回收站".into(),
                    _ => list.path.clone(),
                };
                let loaded = list.items.len();
                let mut count = match list.total.filter(|n| *n > 0) {
                    _ if list.page == 0 => String::new(),
                    None if loaded == 0 => String::new(),
                    Some(total) => format!("{total} 项"),
                    None if list.more => format!("已加载 {loaded} 项"),
                    _ => format!("{loaded} 项"),
                };
                if !list.checked.is_empty() {
                    if !count.is_empty() {
                        count.push_str(" · ");
                    }
                    count.push_str(&format!("已选 {} 项", list.checked.len()));
                }
                (title, count)
            }
            Page::Transfers => ("传输".into(), String::new()),
            Page::Sync if app.rules.is_empty() => ("同步".into(), String::new()),
            Page::Sync => ("同步".into(), format!("{} 条规则", app.rules.len())),
            Page::More => ("更多".into(), String::new()),
            Page::Shares => {
                let mut count = String::new();
                if let Some(panel) = &app.share {
                    if panel.total > 0 {
                        count = if panel.records.len() < panel.total {
                            format!("已加载 {} / {} 条", panel.records.len(), panel.total)
                        } else {
                            format!("{} 条", panel.total)
                        };
                    }
                    if !panel.selected.is_empty() {
                        count.push_str(&format!(" · 已选 {} 条", panel.selected.len()));
                    }
                }
                ("分享管理".into(), count)
            }
            Page::Settings => ("设置".into(), String::new()),
        };
        let x = area.x + 2;
        let count = if count.is_empty() {
            count
        } else {
            format!("· {count} ")
        };
        let room = right.saturating_sub(x + 3);
        let n = width(&count).min(room.saturating_sub(6));
        let title = format!(
            " {} ",
            clipped(&safe(&title), room.saturating_sub(n + 2) as usize)
        );
        self.text(Rect::new(x, area.y, room, 1), &title, STRONG);
        self.text(Rect::new(x + width(&title), area.y, n, 1), &count, GRAY);
        if app.page == Page::Transfers
            && let Some(id) = &app.rule_scope
        {
            let name = app
                .rules
                .iter()
                .find(|r| &r.id == id)
                .map_or("已删除", |r| r.spec.name.as_str());
            let suffix = if app.filter == crate::protocol::Filter::Unknown {
                " 规则 · 待处理 "
            } else {
                " 规则 "
            };
            let pos = x + width(&title);
            self.text(Rect::new(pos, area.y, 2, 1), "· ", GRAY);
            let available = right.saturating_sub(pos + 2);
            let name = clipped(&safe(name), available.saturating_sub(width(suffix)).into());
            self.text(
                Rect::new(pos + 2, area.y, available, 1),
                &format!("{name}{suffix}"),
                GOLD,
            );
        }
        match app.page {
            Page::Files | Page::Trash => self.files(area, app),
            Page::Transfers => self.transfers(area, app),
            Page::Sync => self.rules(area, app),
            Page::More => self.more(area, app),
            Page::Shares => self.sent_shares(area, app),
            Page::Settings => self.settings(area, app),
        }
    }

    pub(super) fn group(&mut self, area: Rect, y: u16, label: &str, suffix: &str) {
        let x = area.x + 3;
        let right = area.right() - 3;
        self.text(Rect::new(x, y, area.width - 6, 1), label, GRAY);
        let start = x + width(label) + 2;
        let gap = if suffix.is_empty() {
            0
        } else {
            width(suffix) + 2
        };
        let n = right.saturating_sub(start + gap);
        self.text(Rect::new(start, y, n, 1), &"─".repeat(n.into()), SOFT);
        self.right(right, y, suffix, GRAY);
    }

    pub(super) fn entry(&mut self, row: Rect, index: usize, focused: bool) {
        if focused {
            self.highlight(row);
        }
        self.hit(row, Hit::Row(index));
    }

    fn rules(&mut self, area: Rect, app: &mut App) {
        let x = area.x + 3;
        let right = area.right() - 3;
        let stride = 2 + self.row_gap;
        let capacity = (area.height - 4) / stride;
        app.sync.fit(app.rules.len(), capacity.into());
        if app.rules.is_empty() {
            self.center(area, "没有同步规则", GRAY);
            return;
        }
        let mut y = area.y + 2;
        for (index, rule) in app
            .rules
            .iter()
            .enumerate()
            .skip(app.sync.top)
            .take(capacity.into())
        {
            let focused = !app.nav && app.tools.is_none() && index == app.sync.index;
            self.entry(Rect::new(x - 1, y, area.width - 4, 2), index, focused);
            if focused {
                self.text(Rect::new(x, y, 1, 1), "›", STRONG);
            }
            self.rule_title(Rect::new(x + 3, y, right - x - 3, 1), rule);
            let (source, target) = super::rule_paths(&rule.spec);
            let label = if rule.issues > 0 {
                format!("待处理 {}", rule.issues)
            } else if rule.last_error.is_some() {
                "扫描失败".into()
            } else {
                String::new()
            };
            self.right(right, y + 1, &label, GOLD);
            let room = right - x - 8 - width(&label);
            let left_room = width(&source).min(room - width(&target).min(room / 2));
            let source = rule_path(&source, left_room);
            let target = rule_path(&target, room - width(&source));
            self.text(
                Rect::new(x + 3, y + 1, right - x - 3, 1),
                &format!("{source} → {target}"),
                GRAY,
            );
            y += stride;
        }
    }

    fn more(&mut self, area: Rect, app: &App) {
        let card = Rect::new(area.x + 3, area.y + 2, area.width - 6, 5);
        let focused = !app.nav && app.tools.is_none();
        let edge = if focused { STRONG } else { super::EDGE };
        let border = if focused && !self.color {
            BorderType::Thick
        } else {
            BorderType::Rounded
        };
        self.frame.render_widget(
            Block::bordered()
                .border_type(border)
                .border_style(self.style(edge)),
            card,
        );
        let y = card.y + 2;
        let mut x = card.x + 3;
        if self.emoji {
            self.text(Rect::new(x, y, 2, 1), "🔗", FG);
            x += 4;
        }
        self.text(
            Rect::new(x, y, card.right() - x - 5, 1),
            Page::Shares.title(),
            if focused { STRONG } else { FG },
        );
        self.right(
            card.right() - 3,
            y,
            "›",
            if focused { STRONG } else { GRAY },
        );
        self.hit(card, Hit::Key(KeyCode::Enter));
    }

    fn settings(&mut self, area: Rect, app: &App) {
        let download = match app.download_dir() {
            "" => "—",
            path => cloud139::display_path(path),
        };
        let toggle = |on| if on { "[x] 开启" } else { "[ ] 关闭" }.to_owned();
        let settings = [
            ("并行任务数", format!("{} 个  ›", app.limit)),
            ("下载目录", format!("{download}  ›")),
            ("界面颜色", toggle(app.color)),
            ("文件和导航图标", toggle(app.emoji)),
            ("当前版本", crate::tui::version::CURRENT.into()),
            ("重新登录", "›".into()),
            ("退出", "›".into()),
        ];
        let stride = 1 + self.row_gap;
        let x = area.x + 3;
        let mut y = area.y + 2;
        for (index, (name, value)) in settings.into_iter().enumerate() {
            if matches!(index, 0 | 2 | 4) {
                self.group(area, y, ["传输", "界面", "会话"][index / 2], "");
                y += stride;
            }
            if index == 4 {
                // 配置路径只读，不占用键盘光标或鼠标操作行。
                self.text(Rect::new(x + 3, y, 10, 1), "服务器", FG);
                let status = if app.connected {
                    "● 已连接"
                } else {
                    "○ 已断开"
                };
                let peer = safe(&app.peer);
                let end = area.right() - 3;
                let w = width(&peer).min(end - x - 24);
                self.text(Rect::new(end - w, y, w, 1), &peer, GRAY);
                self.right(
                    end - w - 2,
                    y,
                    status,
                    if app.connected { super::GREEN } else { GOLD },
                );
                y += stride;
                let path = app.config_path.as_deref().unwrap_or("—");
                let rows = self.config_path(area, y, path, stride);
                y += rows + self.row_gap;
            }
            let focused = !app.nav && app.tools.is_none() && index == app.settings.index;
            self.entry(Rect::new(x - 1, y, area.width - 4, 1), index, focused);
            if focused {
                self.text(Rect::new(x, y, 1, 1), "›", STRONG);
            }
            self.text(Rect::new(x + 3, y, 20, 1), name, FG);
            let right = area.right() - 3;
            if index == 1 {
                let room = right - (x + 3 + width(name) + 2);
                let w = width(&safe(&value)).min(room);
                self.tail_text(Rect::new(right - w, y, w, 1), &value, FG);
            } else if index == 4 {
                let marker = app.server_version.as_ref().map_or("", |v| v.marker());
                let update = app
                    .update
                    .available()
                    .map_or_else(String::new, |v| format!("  有新版本 {v}"));
                let room = right - (x + 3 + width(name) + 2);
                let hints = clipped(
                    &format!("{marker}{update}"),
                    room.saturating_sub(width(&value) + 3).into(),
                );
                self.right(right, y, "›", FG);
                self.right(right - 3, y, &hints, GOLD);
                self.right(
                    right - 3 - width(&hints),
                    y,
                    &clipped(&value, (room - 3).into()),
                    FG,
                );
            } else {
                let ink = if value.starts_with("[ ]") { GRAY } else { FG };
                self.right(right, y, &value, ink);
            }
            // 下一组标题前始终留一行。
            y += if matches!(index, 1 | 3) { 2 } else { stride };
        }
    }

    fn config_path(&mut self, area: Rect, y: u16, path: &str, stride: u16) -> u16 {
        let label = "配置文件";
        let x = area.x + 6;
        self.text(Rect::new(x, y, width(label), 1), label, FG);
        let start = x + width(label) + 2;
        let right = area.right() - 3;
        let path = safe(cloud139::display_path(path));
        if width(&path) <= right - start {
            self.right(right, y, &path, GRAY);
            return 1;
        }
        // 为当前版本、重新登录、退出和下边框留出空间。
        let lines = super::files::wrapped(&path, right - start);
        let rows = lines
            .len()
            .min((area.bottom() - 2 - 2 * stride - self.row_gap - y).into());
        let mut remaining = path.as_str();
        for (i, line) in lines.iter().take(rows).enumerate() {
            let rect = Rect::new(start, y + i as u16, right - start, 1);
            if i + 1 == rows {
                self.tail_text(rect, remaining, GRAY);
            } else {
                self.text(rect, line, GRAY);
                remaining = &remaining[line.len()..];
            }
        }
        rows as u16
    }
}
