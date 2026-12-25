use super::{
    App, FG, GOLD, GRAY, Hit, Page, RED, SOFT, STRONG, Screen, clipped, datetime, safe, width,
};
use crate::protocol::View;
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

impl Screen<'_, '_> {
    pub(super) fn main(&mut self, area: Rect, app: &mut App) {
        self.border(area, "", true);
        self.hit(area, Hit::Body);
        let right = self.toolbar(area, app);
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
                let count = match list.total {
                    _ if list.page == 0 => String::new(),
                    Some(total) => format!("{total} 项"),
                    None if list.more => format!("已加载 {loaded} 项"),
                    _ => format!("{loaded} 项"),
                };
                (title, count)
            }
            Page::Transfers => {
                let count = app.filtered_tasks().count();
                let label = if app.totals.page > 0 || app.totals.more {
                    format!("本页 {count} 项")
                } else {
                    format!("{count} 项")
                };
                ("传输".into(), label)
            }
            Page::Sync => ("同步".into(), format!("{} 条规则", app.rules.len())),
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
        match app.page {
            Page::Files | Page::Trash => self.files(area, app),
            Page::Transfers => self.transfers(area, app),
            Page::Sync => self.rules(area, app),
            Page::Settings => self.settings(area, app),
        }
    }

    fn toolbar(&mut self, area: Rect, app: &App) -> u16 {
        let tools = app.toolbar();
        let split = if app.page == Page::Files {
            3
        } else {
            tools.len()
        };
        let mut start = area.right() - 3;
        for (offset, group) in [(0, &tools[..split]), (split, &tools[split..])] {
            if group.is_empty() {
                continue;
            }
            let len = group.iter().map(|(_, s)| width(s) + 3).sum::<u16>() - 3;
            let (mut x, y) = if offset == 0 {
                start -= len;
                self.text(
                    Rect::new(start - 1, area.y, len + 2, 1),
                    &" ".repeat((len + 2).into()),
                    FG,
                );
                (start, area.y)
            } else {
                (area.x + (area.width - len) / 2, area.bottom() - 2)
            };
            for (i, &(key, label)) in group.iter().enumerate() {
                let w = width(label);
                let rect = Rect::new(x, y, w, 1);
                let focus = !app.nav && app.tools == Some(i + offset);
                if focus {
                    self.highlight(Rect::new(x - 1, y, w + 2, 1));
                }
                let color = if matches!(key, KeyCode::Delete | KeyCode::Char('x')) {
                    RED
                } else if focus {
                    STRONG
                } else if offset == 0 {
                    FG
                } else {
                    GRAY
                };
                self.text(rect, label, color);
                if let Some((shortcut, _)) = label.split_once(' ') {
                    self.text(rect, shortcut, GRAY);
                }
                self.hit(rect, Hit::Key(key));
                x += w + 3;
            }
        }
        start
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
        let stride = if area.height >= 25 { 4 } else { 3 };
        let capacity = (area.height - 5) / stride;
        app.sync.fit(app.rules.len(), capacity.into());
        let enabled = app.rules.iter().filter(|rule| !rule.paused).count();
        self.group(area, area.y + 2, "同步规则", &format!("{enabled} 条已启用"));
        if app.rules.is_empty() {
            self.text(
                Rect::new(x, area.y + 4, area.width - 6, 1),
                "没有同步规则 · 按 n 新建规则",
                GRAY,
            );
            return;
        }
        for (offset, rule) in app
            .rules
            .iter()
            .skip(app.sync.top)
            .take(capacity.into())
            .enumerate()
        {
            let index = app.sync.top + offset;
            let y = area.y + 4 + offset as u16 * stride;
            let focused = !app.nav && app.tools.is_none() && index == app.sync.index;
            self.entry(Rect::new(x - 1, y, area.width - 4, 2), index, focused);
            if focused {
                self.text(Rect::new(x, y, 1, 1), "›", STRONG);
            }
            let (label, color) = if rule.issues > 0 {
                (format!("! 待处理 {}", rule.issues), GOLD)
            } else if rule.paused {
                ("已暂停".into(), GRAY)
            } else {
                ("已启用".into(), FG)
            };
            self.right(right, y, &label, color);
            let interval = format!("每 {} 分钟", rule.spec.interval_minutes);
            let room = right - x - 9 - width(&interval) - width(&label);
            let name = clipped(&safe(&rule.spec.name), room.into());
            self.text(Rect::new(x + 3, y, room, 1), &name, STRONG);
            self.text(
                Rect::new(x + 6 + width(&name), y, width(&interval), 1),
                &interval,
                GRAY,
            );
            let (source, target) = if rule.spec.upload {
                (&rule.spec.local, &rule.spec.cloud)
            } else {
                (&rule.spec.cloud, &rule.spec.local)
            };
            self.text(
                Rect::new(x + 3, y + 1, right - x - 3, 1),
                &format!("{source}  →  {target}"),
                GRAY,
            );
        }
        if let Some(rule) = app.rules.get(app.sync.index) {
            let detail = if rule.detail.is_empty() {
                format!("上次扫描 {}", datetime(rule.last_attempt))
            } else {
                rule.detail.clone()
            };
            self.text(Rect::new(x, area.bottom() - 2, right - x, 1), &detail, GRAY);
        }
    }

    fn settings(&mut self, area: Rect, app: &App) {
        let download = match app.download_dir() {
            "" => "—",
            path => path,
        };
        let toggle = |on| if on { "[x] 开启" } else { "[ ] 关闭" }.to_owned();
        let settings = [
            ("并行任务数", format!("{} 个  ›", app.limit)),
            ("下载目录", format!("{download}  ›")),
            ("界面颜色", toggle(app.color)),
            ("文件和导航图标", toggle(app.emoji)),
            ("退出", "›".into()),
        ];
        let stride = if area.height >= 25 { 2 } else { 1 };
        let x = area.x + 3;
        let mut y = area.y + 2;
        for (index, (name, value)) in settings.into_iter().enumerate() {
            if index % 2 == 0 {
                self.group(area, y, ["传输", "界面", "会话"][index / 2], "");
                y += 2;
            }
            if index == 4 {
                // 配置路径只读，不占用键盘光标或鼠标操作行。
                let path = app.config_path.as_deref().unwrap_or("—");
                let rows = self.config_path(area, y, path);
                y += stride.max(rows);
            }
            let focused = !app.nav && index == app.settings.index;
            self.entry(Rect::new(x - 1, y, area.width - 4, 1), index, focused);
            if focused {
                self.text(Rect::new(x, y, 1, 1), "›", STRONG);
            }
            self.text(Rect::new(x + 3, y, 20, 1), name, FG);
            let right = area.right() - 3;
            if index == 1 {
                let room = right - (x + 3 + width(name) + 2);
                let w = width(&safe(&value)).min(room);
                self.path(Rect::new(right - w, y, w, 1), &value, FG);
            } else {
                let ink = if value.starts_with("[ ]") { GRAY } else { FG };
                self.right(right, y, &value, ink);
            }
            y += stride + (index % 2) as u16;
        }
        self.text(
            Rect::new(x, area.bottom() - 2, area.width - 6, 1),
            "Enter 修改 · + / - 调整并行任务数（1–16）",
            GRAY,
        );
    }

    fn config_path(&mut self, area: Rect, y: u16, path: &str) -> u16 {
        let label = "配置文件";
        let x = area.x + 6;
        self.text(Rect::new(x, y, width(label), 1), label, FG);
        let start = x + width(label) + 2;
        let right = area.right() - 3;
        let path = safe(path);
        if width(&path) <= right - start {
            self.right(right, y, &path, GRAY);
            return 1;
        }
        // 为退出行和页脚留出空间。超长路径在最后一行保留文件名。
        let lines = super::files::wrapped(&path, right - start);
        let rows = lines.len().min((area.bottom() - 3 - y).into());
        let mut remaining = path.as_str();
        for (i, line) in lines.iter().take(rows).enumerate() {
            let rect = Rect::new(start, y + i as u16, right - start, 1);
            if i + 1 == rows {
                self.path(rect, remaining, GRAY);
            } else {
                self.text(rect, line, GRAY);
                remaining = &remaining[line.len()..];
            }
        }
        rows as u16
    }
}
