mod directory;
mod panels;
mod popup;
mod upload;

use crate::app::{App, PAGES, Target, Zone};
use crate::model::{Job, Row};
use crossterm::event::KeyCode::{self, Char};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, BorderType, Clear, Paragraph},
};
use unicode_width::UnicodeWidthStr;

const BG: Color = Color::Rgb(23, 23, 23);
const FG: Color = Color::Rgb(222, 222, 222);
const STRONG: Color = Color::Rgb(250, 250, 250);
const GRAY: Color = Color::Rgb(162, 162, 162);
const CONNECTED: Color = Color::Rgb(98, 205, 138);
const EDGE: Color = Color::Rgb(104, 104, 104);
const DIM_EDGE: Color = Color::Rgb(80, 80, 80);
const GOLD: Color = Color::Rgb(226, 185, 124);
const SOFT: Color = Color::Rgb(65, 65, 65);
const DANGER: Color = Color::Rgb(230, 161, 148);
const FOCUS: Color = Color::Rgb(48, 48, 48);

fn width(s: &str) -> u16 {
    s.width() as u16
}

struct Screen<'a, 'b> {
    frame: &'a mut Frame<'b>,
    hits: Vec<(Rect, Target)>,
    plain: bool,
    alerts: bool,
}

impl Screen<'_, '_> {
    fn style(&self, color: Color) -> Style {
        if self.plain {
            Style::default()
        } else {
            let ink = if !self.alerts && matches!(color, GOLD | DANGER) {
                FG
            } else {
                color
            };
            let style = Style::default().fg(ink);
            if color == STRONG {
                style.add_modifier(Modifier::BOLD)
            } else {
                style
            }
        }
    }
    fn text(&mut self, x: u16, y: u16, space: u16, s: &str, color: Color) {
        let style = self.style(color);
        self.frame.render_widget(
            Line::raw(s).style(style),
            Rect::new(x, y, space.min(width(s)), 1),
        );
    }
    fn hit(&mut self, x: u16, y: u16, w: u16, target: Target) {
        self.hits.push((Rect::new(x, y, w, 1), target));
    }
    fn button(&mut self, x: u16, y: u16, s: &str, color: Color, target: Target) {
        let w = width(s);
        self.text(x, y, w, s, color);
        self.hit(x, y, w, target);
    }
    fn highlight(&mut self, x: u16, y: u16, w: u16) {
        let style = if self.plain {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default().bg(FOCUS)
        };
        self.frame
            .buffer_mut()
            .set_style(Rect::new(x, y, w, 1), style);
    }
    fn border(&mut self, rect: Rect, title: &str, color: Color) {
        self.frame.render_widget(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(self.style(color))
                .title(Line::raw(title).style(self.style(GRAY))),
            rect,
        );
    }
    fn right(&mut self, x: u16, y: u16, label: &str, color: Color) {
        let w = width(label);
        self.text(x.saturating_sub(w), y, w, label, color);
    }
    fn rule(&mut self, r: Rect, y: u16) {
        let w = r.width - 6;
        self.text(r.x + 3, y, w, &"─".repeat(w.into()), SOFT);
    }
    fn navigation(&mut self, a: &App, r: Rect) {
        // 垃圾桶和齿轮显式使用 emoji 字形，图标统一预留两列。
        let icons = ["📂", "↑↓", "🔄", "🗑️", "⚙️"];
        self.border(
            r,
            " >cloud139 ",
            if a.zone == Zone::Nav { EDGE } else { DIM_EDGE },
        );
        let x = r.x + 2;
        self.hits.push((r, Target::Navigation(None)));
        for (index, name) in PAGES.iter().enumerate() {
            let y = r.y + 2 + index as u16 * 2;
            let active = a.page == index;
            if active {
                self.highlight(r.x + 1, y, r.width - 2);
            }
            if active && a.zone == Zone::Nav {
                self.text(r.x + 1, y, 1, "›", STRONG);
            }
            if a.emoji {
                self.text(x, y, 2, icons[index], FG);
            }
            let name_x = x + if a.emoji { 3 } else { 0 };
            self.text(name_x, y, 8, name, if active { STRONG } else { GRAY });
            if index == 1 {
                let jobs = a.jobs.iter().filter(|job| job.active()).count();
                self.text(r.right() - 5, y, 3, &format!("{jobs:>3}"), GRAY);
            } else if index == 2 && a.conflict {
                self.text(r.right() - 3, y, 1, "!", GOLD);
            }
            self.hit(r.x + 1, y, r.width - 2, Target::Navigation(Some(index)));
        }
        let (used, total) = (38u32, 100u32);
        let capacity = format!("{used}/{total} GB");
        let right = r.right() - 2;
        let y = r.bottom() - 2;
        // 容量数字优先，剩余列用粗细线区分已用和可用空间。
        let cells = (right - x).saturating_sub(width(&capacity) + 1);
        let filled = ((u32::from(cells) * used + total / 2) / total) as u16;
        self.text(x, y, filled, &"━".repeat(filled.into()), FG);
        self.text(
            x + filled,
            y,
            cells - filled,
            &"─".repeat((cells - filled).into()),
            EDGE,
        );
        self.right(right, y, &capacity, GRAY);
    }

    fn status(&mut self, a: &App, w: u16, y: u16, popup: Option<Rect>) {
        let endpoint = a.endpoint.to_string();
        let gap = if a.wide { 3 } else { 2 };
        let mut right = w - 2;
        for (key, label) in [('q', "q 离开"), ('?', "? 帮助")] {
            right -= width(label);
            self.button(right, y, label, GRAY, Target::Key(Char(key)));
            right -= gap;
        }

        let count = |up| {
            a.jobs
                .iter()
                .filter(|j| j.active() && j.upload == up)
                .count()
        };
        let uploads = format!("↑ 上传 {}", count(true));
        let downloads = format!("↓ 下载 {}", count(false));
        let sync = if a.conflict {
            ("! 同步冲突 1", GOLD, Target::Key(Char('!')))
        } else if a.rules.iter().any(|r| r.enabled) {
            ("同步正常", GRAY, Target::Page(2))
        } else {
            ("同步已暂停", GRAY, Target::Page(2))
        };
        let menu = "m 菜单";
        let needed = width(&uploads)
            + width(&downloads)
            + width(sync.0)
            + gap * 2
            + if a.wide { 0 } else { width(menu) + gap };
        // 窄屏、长 IPv6 地址或高弹窗下，为连接地址保留完整的一行。
        let mut x = 2;
        let indicator = "● ";
        let connection_width = width(indicator) + width(&endpoint);
        let inline = x + connection_width + gap + needed <= right
            && popup.is_none_or(|rect| rect.bottom() <= y);
        let row = if inline { y } else { y + 1 };
        self.text(x, row, width(indicator), indicator, CONNECTED);
        self.text(x + width(indicator), row, width(&endpoint), &endpoint, GRAY);
        if inline {
            x += connection_width + gap;
        }
        if !a.wide {
            // 临时折叠侧栏时保留导航焦点，避免窗口缩放改变下一次按键的目标。
            if a.zone == Zone::Nav {
                self.highlight(x - 1, y, width(menu) + 2);
                self.text(x - 1, y, 1, "›", STRONG);
            }
            self.button(x, y, menu, FG, Target::Key(Char('m')));
            x += width(menu) + gap;
        }
        for label in [&uploads, &downloads] {
            self.button(x, y, label, GRAY, Target::Page(1));
            x += width(label) + gap;
        }
        self.button(x, y, sync.0, sync.1, sync.2);
        x += width(sync.0) + gap;
        let hint = match (a.zone, a.page) {
            (Zone::Tools, _) => "←→ 切换  Enter 执行",
            (Zone::Nav, _) => "↑↓ 切页   → / Enter 聚焦内容",
            (_, 0) if a.drive.row(a.drive.view.focus) == Some(Row::Parent) => "Enter 上一级",
            (_, 0) if a.drive.row(a.drive.view.focus) == Some(Row::More) => "Enter 加载更多",
            (_, 0) if a.wide && a.drive.current().is_some_and(|item| item.folder()) => {
                "← 导航   Space 选择   Enter 进入"
            }
            (_, 0) if a.wide => "← 导航   Space 选择   Enter 操作",
            (_, 0) => "Enter 打开",
            (_, 1) if !a.jobs.is_empty() => "↑↓ 移动   Enter 详情   Tab 操作",
            (_, 3) if !a.drive.trash.is_empty() => "↑↓ 移动   Tab 操作",
            (_, 2) if a.wide => "↑↓ 移动   Enter 查看",
            (_, 4) if a.wide => "↑↓ 移动   Enter 修改",
            _ => "Esc 返回",
        };
        if right >= x + width(hint) {
            self.text(right - width(hint), y, width(hint), hint, GRAY);
        }
    }

    fn tools(&mut self, a: &App, mut x: u16, y: u16, indices: std::ops::Range<usize>) {
        let tools = a.tools();
        for i in indices {
            let (label, key) = tools[i];
            let focused = a.zone == Zone::Tools && i == a.toolbar;
            let len = width(label);
            if focused {
                self.highlight(x - 1, y, len + 2);
            }
            self.button(
                x,
                y,
                label,
                if matches!(label, "Del 永久删除" | "c 清空回收站") {
                    DANGER
                } else if focused {
                    STRONG
                } else if i < 3 {
                    FG
                } else {
                    GRAY
                },
                Target::Key(key),
            );
            if let Some((hotkey, _)) = label.split_once(' ') {
                self.text(x, y, width(hotkey), hotkey, GRAY);
            }
            x += len + 3;
        }
    }

    fn top_tools(&mut self, a: &App, r: Rect) -> u16 {
        let tools = a.tools();
        let count = tools.len().min(3);
        let right = r.right() - 3;
        if count == 0 {
            return right;
        }
        let len = tools[..count]
            .iter()
            .map(|(label, _)| width(label) + 3)
            .sum::<u16>()
            - 3;
        let x = right - len;
        self.text(x - 1, r.y, len + 2, &" ".repeat(usize::from(len + 2)), FG);
        self.tools(a, x, r.y, 0..count);
        x
    }

    fn files(&mut self, a: &App, r: Rect, stride: u16) {
        let drive = &a.drive;
        let view = &drive.view;
        let total = drive.rows.len();
        let loaded = drive.count();
        let title = if view.query.is_empty() {
            format!(" {} ", view.display_dir())
        } else {
            format!(" 搜索结果 · {} ", view.query)
        };
        let count = format!("· {total} 项 ");
        self.border(r, "", EDGE);
        let left = r.x + 2;
        let right = r.right() - 2;
        let y = r.y;
        // 主操作嵌在上边框，长路径只占用标题的剩余列。
        let tools_x = self.top_tools(a, r);
        let title_width = width(&title).min(tools_x - left - width(&count) - 3);
        self.text(left, y, title_width, &title, STRONG);
        self.hit(left, y, title_width, Target::Root);
        self.text(left + title_width, y, width(&count), &count, GRAY);

        let first = view.top;
        let end = (first + a.height).min(drive.row_count());
        let name = |item: &crate::model::Item| {
            if view.query.is_empty() {
                item.name()
            } else {
                &item.path
            }
            .to_owned()
        };
        let longest = (first..end)
            .filter_map(|index| match drive.row(index) {
                Some(Row::Item(i)) => Some(width(&name(&drive.files[i])) + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let check_x = left + 2;
        let file = check_x + 4;
        let label_x = file + if a.emoji { 3 } else { 0 };
        let columns = right - label_x;
        let time = longest.saturating_add(34) <= columns;
        let size = longest.saturating_add(12) <= columns;
        let size_right = if time { right - 22 } else { right };
        let name_end = if size { size_right - 12 } else { right };
        if size {
            self.text(size_right - 4, y + 2, 4, "大小", GRAY);
        }
        if time {
            let stamp = "修改时间 (UTC+8)";
            self.text(right - width(stamp), y + 2, width(stamp), stamp, GRAY);
        }
        self.text(
            file,
            y + 2,
            10,
            if view.query.is_empty() {
                "名称"
            } else {
                "云端路径"
            },
            GRAY,
        );
        if total == 0 {
            self.text(
                left,
                y + 4 + view.first_item() as u16 * stride,
                r.width - 4,
                if view.query.is_empty() {
                    "目录为空 · 按 u 上传或 F10 新建目录"
                } else {
                    "未找到匹配项 · 按 / 重新搜索"
                },
                GRAY,
            );
        }
        for index in first..end {
            let row = y + 2 + (index - first + 1) as u16 * stride;
            let active = index == view.focus && a.zone == Zone::Main;
            if active {
                self.highlight(r.x + 1, row, r.width - 2);
                self.text(left, row, 1, "›", STRONG);
            }
            self.hit(r.x + 1, row, r.width - 2, Target::Row(index));
            let item = match drive.row(index) {
                Some(Row::Parent) => {
                    // 返回行不参与勾选，箭头借用复选框的三列，给宽字形留出空间。
                    if a.emoji {
                        self.text(check_x, row, 3, "⮌  ", GRAY);
                    }
                    self.text(if a.emoji { file } else { check_x }, row, 6, "上一级", GRAY);
                    continue;
                }
                Some(Row::More) => {
                    self.text(check_x, row, 14, "[加载更多]", STRONG);
                    continue;
                }
                Some(Row::Item(i)) => &drive.files[i],
                None => continue,
            };
            let selected = drive.selected.contains(&item.path);
            self.button(
                check_x,
                row,
                if selected { "[x]" } else { "[ ]" },
                if selected { STRONG } else { GRAY },
                Target::Check(index),
            );
            let metadata = if active { FG } else { GRAY };
            if size {
                self.text(
                    size_right - 9,
                    row,
                    9,
                    &format!("{:>9}", item.size),
                    metadata,
                );
            }
            if time {
                self.text(right - 19, row, 19, &item.date, metadata);
            }
            if a.emoji {
                self.text(file, row, 2, item.icon(), FG);
            }
            let mut label = name(item);
            if item.folder() {
                label.push('/');
            }
            let color = if item.folder() { STRONG } else { FG };
            self.text(label_x, row, name_end - label_x, &label, color);
            if !view.query.is_empty()
                && let Some(pos) = label.find(&view.query)
            {
                let x = label_x.saturating_add(width(&label[..pos]));
                if x < name_end {
                    self.text(x, row, name_end - x, &view.query, GOLD);
                }
            }
        }
        let bottom = r.bottom() - 2;
        if a.message.is_empty() {
            self.text(
                left,
                bottom,
                18,
                &format!("已选 {} 项", drive.selected.len()),
                GRAY,
            );
            let amount = format!("已加载 {loaded} / {total}");
            self.text(
                right - width(&amount),
                bottom,
                width(&amount),
                &amount,
                GRAY,
            );
            self.tools(a, left + (r.width - 4) / 2 - 9, bottom, 3..5);
        } else {
            self.text(left, bottom, r.width - 4, &a.message, FG);
        }
    }
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let (w, h) = (area.width, area.height);
    app.wide = w >= 100;
    let mut screen = Screen {
        frame,
        hits: vec![],
        plain: app.plain,
        alerts: app.alerts,
    };
    if w < 80 || h < 24 {
        screen.frame.render_widget(
            Paragraph::new(format!(
                "cloud139 · {w}×{h}\n请将终端放大到 80×24\n按 Ctrl+C 退出"
            )),
            area,
        );
    } else {
        if !app.plain {
            screen
                .frame
                .buffer_mut()
                .set_style(area, Style::default().bg(BG));
        }
        let x = if app.wide { 24 } else { 1 };
        let panel = Rect::new(x, 1, w - x - 1, h - 4);
        let stride = if h >= 28 { 2 } else { 1 };
        app.height = ((panel.height - 6) / stride) as usize;
        app.ensure_visible();
        if app.wide {
            screen.navigation(app, Rect::new(1, panel.y, 21, panel.height));
        }
        let popup = app.modal.as_ref().map(|m| popup::bounds(m, area));
        screen.status(app, w, h - 2, popup);
        if app.page == 0 {
            screen.files(app, panel, stride);
        } else {
            screen.extra(app, panel);
        }
        if let Some(rect) = popup {
            screen.popup(app, rect);
        }
    }
    app.hits = screen.hits;
}
