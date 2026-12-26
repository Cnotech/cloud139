mod actions;
mod background;
mod check;
mod conflict;
mod details;
mod files;
mod form;
mod lists;
mod modal;
mod picker;
mod popup;
mod relogin;
mod review;
mod status_bar;
mod transfers;

use chrono::{DateTime, FixedOffset};
use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::app::{App, Hit, Page};
use crate::protocol::{Account, Item, RuleSpec, Status};

fn rule_paths(rule: &RuleSpec) -> (String, String) {
    let local = cloud139::display_path(&rule.local).to_owned();
    let cloud = format!("cloud:{}", rule.cloud);
    if rule.upload {
        (local, cloud)
    } else {
        (cloud, local)
    }
}

const STRONG: Color = Color::Rgb(250, 250, 250);
const DIM_EDGE: Color = Color::Rgb(80, 80, 80);
const SOFT: Color = Color::Rgb(65, 65, 65);
const FG: Color = Color::Rgb(222, 222, 222);
const GRAY: Color = Color::Rgb(162, 162, 162);
const EDGE: Color = Color::Rgb(104, 104, 104);
const GOLD: Color = Color::Rgb(226, 185, 124);
const RED: Color = Color::Rgb(230, 161, 148);
const GREEN: Color = Color::Rgb(98, 205, 138);

pub(super) fn draw(frame: &mut Frame<'_>, app: &mut App) {
    let area = frame.area();
    app.wide = area.width >= 100;
    app.small = area.width < 80 || area.height < 24;
    if let Some(i) = app.tools
        && i >= app.toolbar().len()
    {
        app.tools = None;
    }
    let mut screen = Screen {
        frame,
        color: app.color,
        submitting: app.submitting.is_some(),
        emoji: app.emoji,
        // 30 行能在设置页容纳三个分组和九个条目。整帧共用条目间距，续行不留空。
        row_gap: u16::from(area.height >= 30),
        hits: Vec::new(),
    };
    if screen.color {
        screen
            .frame
            .buffer_mut()
            .set_style(area, Style::default().fg(FG));
    }
    if app.small {
        screen.center(area, "终端至少需要 80 列 × 24 行", GOLD);
        screen.status(area, app);
    } else {
        let x = if app.wide { 24 } else { 1 };
        let body = Rect::new(x, 1, area.width - x - 1, area.height - 4);
        if app.ready() || (!app.connected && app.account == Account::Ready && app.fatal.is_none()) {
            if app.wide {
                screen.navigation(Rect::new(1, body.y, 21, body.height), app);
            }
            screen.main(body, app);
        } else {
            screen.connection(Rect::new(1, 1, area.width - 2, area.height - 4), app);
        }
        if !app.ready() {
            screen.hits.clear();
        }
        screen.status(area, app);
        if app.ready() && !app.wide && app.nav && app.dialogs.is_empty() {
            screen.hits.clear();
            screen.nav_menu(area, app);
        }
    }
    if !app.dialogs.is_empty() {
        screen.hits.clear();
        screen.popup(area, app);
    }
    app.hits = screen.hits;
}

struct Screen<'a, 'b> {
    frame: &'a mut Frame<'b>,
    color: bool,
    submitting: bool,
    emoji: bool,
    row_gap: u16,
    hits: Vec<(Rect, Hit)>,
}

impl Screen<'_, '_> {
    fn style(&self, color: Color) -> Style {
        if self.color {
            let style = Style::default().fg(color);
            if color == STRONG {
                style.add_modifier(Modifier::BOLD)
            } else {
                style
            }
        } else {
            Style::default()
        }
    }

    fn border(&mut self, area: Rect, title: &str, focused: bool) {
        let edge = if focused { EDGE } else { DIM_EDGE };
        let title = if title.is_empty() {
            String::new()
        } else {
            format!(" {title} ")
        };
        self.frame.render_widget(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(self.style(edge))
                .title(Line::raw(title).style(self.style(GRAY))),
            area,
        );
    }

    fn line(&mut self, area: Rect, line: Line<'_>) {
        if area.width != 0 && area.height != 0 {
            self.frame.render_widget(line, Rect { height: 1, ..area });
        }
    }

    fn text(&mut self, area: Rect, value: &str, color: Color) {
        let label = clipped(&safe(value), area.width.into());
        let area = Rect {
            width: width(&label).min(area.width),
            ..area
        };
        self.line(area, Line::styled(label, self.style(color)));
    }

    fn center(&mut self, area: Rect, text: &str, color: Color) {
        let y = area.y + area.height / 2;
        self.line(
            Rect::new(area.x, y, area.width, 1),
            Line::styled(safe(text), self.style(color)).alignment(Alignment::Center),
        );
    }

    fn hit(&mut self, area: Rect, hit: Hit) {
        if area.width != 0 && area.height != 0 {
            self.hits.push((area, hit));
        }
    }

    fn button(&mut self, mut area: Rect, label: &str, hit: Hit, focus: bool) -> u16 {
        area.width = area.width.min(width(label));
        area.height = 1;
        if focus {
            self.option(area);
        }
        self.text(area, label, if focus { STRONG } else { GRAY });
        self.hit(area, hit);
        area.width
    }

    fn highlight(&mut self, area: Rect) {
        self.shade(area, Color::Rgb(48, 48, 48));
    }

    fn option(&mut self, area: Rect) {
        self.shade(area, Color::Rgb(59, 59, 59));
    }

    fn shade(&mut self, area: Rect, background: Color) {
        let style = if self.color {
            Style::default().bg(background)
        } else {
            Style::default().add_modifier(Modifier::REVERSED)
        };
        self.frame.buffer_mut().set_style(area, style);
    }

    fn navigation(&mut self, area: Rect, app: &App) {
        self.border(area, ">cloud139", app.nav);
        self.hit(area, Hit::NavArea);
        for (index, page) in Page::ALL.iter().copied().enumerate() {
            let y = area.y + 2 + index as u16 * (1 + self.row_gap);
            let row = Rect::new(area.x + 1, y, area.width - 2, 1);
            let selected = app.page == page;
            if selected {
                self.highlight(row);
            }
            if selected && app.nav {
                self.text(row, "›", STRONG);
            }
            self.nav_label(row, page, index, selected);
            if page == Page::Transfers
                && let n = status_bar::active(app)
                && n > 0
            {
                let count = if n > 999 {
                    "99+".to_string()
                } else {
                    format!("{n:>3}")
                };
                self.text(Rect::new(area.right() - 5, row.y, 3, 1), &count, GRAY);
            } else if page == Page::Sync {
                let issues: usize = app.rules.iter().map(|rule| rule.issues).sum();
                if issues > 0 {
                    self.right(
                        area.right() - 2,
                        row.y,
                        &format!("! {}", issues.min(999)),
                        GOLD,
                    );
                }
            }
            self.hit(row, Hit::Nav(page));
        }
        let capacity = Rect::new(area.x + 2, area.bottom() - 2, area.width - 4, 1);
        if let Some(username) = &app.username {
            let row = Rect {
                y: capacity.y - 1,
                ..capacity
            };
            let icon = if self.emoji { "🧑 " } else { "" };
            self.text(row, &format!("{icon}{username}"), FG);
        }
        if let Some((used, total)) = app.quota.filter(|(_, total)| *total > 0) {
            let unit = unit_for(total);
            let label = format!(
                "{}/{} {}",
                amount(used, unit),
                amount(total, unit),
                UNITS[unit]
            );
            if width(&label) >= capacity.width {
                self.text(capacity, &label, GRAY);
                return;
            }
            let cells = capacity.width - width(&label) - 1;
            let count = ((f64::from(cells) * used as f64 / total as f64).round() as u16).min(cells);
            self.line(
                capacity,
                Line::from(vec![
                    Span::styled("━".repeat(count as usize), self.style(FG)),
                    Span::styled("─".repeat((cells - count) as usize), self.style(EDGE)),
                    Span::styled(format!(" {label}"), self.style(GRAY)),
                ]),
            );
        } else {
            self.text(capacity, "容量未知", GRAY);
        }
    }

    fn nav_label(&mut self, row: Rect, page: Page, index: usize, selected: bool) {
        let mut x = row.x + 1;
        if self.emoji {
            let icon = ["📂", "↑↓", "🔄", "🗑️", "⚙️"][index];
            self.text(Rect::new(x, row.y, 2, 1), icon, FG);
            x += 3;
        }
        self.text(
            Rect::new(x, row.y, 8, 1),
            page.title(),
            if selected { STRONG } else { GRAY },
        );
    }

    fn right(&mut self, end: u16, y: u16, text: &str, color: Color) {
        let w = width(text);
        self.text(Rect::new(end.saturating_sub(w), y, w, 1), text, color);
    }

    fn connection(&mut self, area: Rect, app: &App) {
        let title = if app.connected {
            "登录"
        } else {
            "连接服务"
        };
        self.border(area, title, true);
        if !app.connected {
            if let Some(error) = &app.fatal {
                self.center(area, error, RED);
            } else {
                self.center(area, "正在连接…", GRAY);
            }
            return;
        }
        let row = Rect::new(area.x + 2, area.y + 1, area.width - 4, 1);
        let instruction = match &app.account {
            Account::Invalid(_) => "配置无法读取",
            _ if app.login_message.is_empty() => "请使用移动云盘 App 扫码",
            _ => &app.login_message,
        };
        self.line(
            row,
            Line::styled(safe(instruction), self.style(FG)).alignment(Alignment::Center),
        );
        let controls = Rect::new(area.x + 2, area.bottom() - 2, area.width - 4, 1);
        if !matches!(app.account, Account::Invalid(_)) {
            self.button(
                controls,
                "r 刷新二维码",
                Hit::Key(KeyCode::Char('r')),
                false,
            );
            if app.login_running {
                let from = controls.x + 17;
                self.button(
                    Rect::new(from, controls.y, controls.right() - from, 1),
                    "Esc 取消",
                    Hit::Key(KeyCode::Esc),
                    false,
                );
            }
        }
        let Some(lines) = &app.qr else { return };
        self.qr_code(
            Rect::new(
                area.x + 2,
                row.y + 1,
                area.width - 4,
                controls.y - row.y - 1,
            ),
            lines,
        );
    }

    fn qr_code(&mut self, area: Rect, lines: &[String]) {
        let qr_height = lines.len() as u16;
        let qr_width = lines.first().map_or(0, |line| width(line));
        // 最外侧静区仅在屏幕高度不足时由白色画布补齐。
        let room = area.height;
        let trim = qr_height.saturating_sub(room);
        if trim > 4 || qr_width > area.width {
            self.center(area, "请放大窗口以显示二维码", GOLD);
            return;
        }
        let x = area.x + (area.width - qr_width) / 2;
        let vertical_pad = usize::from(trim / 2);
        let visible = lines.len() - usize::from(trim);
        let y = area.y + (room - visible as u16) / 2;
        let white = if self.color {
            Style::default().fg(Color::Black).bg(Color::White)
        } else {
            Style::default().add_modifier(Modifier::REVERSED)
        };
        for (offset, line) in lines.iter().skip(vertical_pad).take(visible).enumerate() {
            self.line(
                Rect::new(x, y + offset as u16, qr_width, 1),
                Line::styled(line, white),
            );
        }
    }
}

fn width(text: &str) -> u16 {
    text.width().min(u16::MAX as usize) as u16
}

fn clipped(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.into();
    }
    if width == 0 {
        return String::new();
    }
    let mut available = width - 1;
    let mut out = String::new();
    for ch in text.chars() {
        let columns = ch.width().unwrap_or(0);
        if columns > available {
            break;
        }
        out.push(ch);
        available -= columns;
    }
    out.push('…');
    out
}

fn safe(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        if ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            escaped.extend(ch.escape_default());
        } else {
            escaped.push(ch);
        }
    }
    escaped
}

const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB", "PB", "EB"];

fn unit_for(bytes: u64) -> usize {
    let magnitude = 63u32.saturating_sub(bytes.leading_zeros()) as usize;
    (magnitude / 10).min(UNITS.len() - 1)
}

fn amount(bytes: u64, unit: usize) -> String {
    if unit == 0 {
        bytes.to_string()
    } else {
        let formatted = format!("{:.1}", bytes as f64 / 1024f64.powi(unit as i32));
        formatted.trim_end_matches(".0").to_string()
    }
}

fn bytes(bytes: u64) -> String {
    let unit = unit_for(bytes);
    format!("{} {}", amount(bytes, unit), UNITS[unit])
}

pub(super) fn size(item: &Item) -> String {
    if item.dir {
        "-".into()
    } else {
        item.size.map(bytes).unwrap_or_else(|| "?".into())
    }
}

pub(super) fn datetime(timestamp: Option<i64>) -> String {
    timestamp
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .zip(FixedOffset::east_opt(8 * 3600))
        .map(|(time, tz)| {
            time.with_timezone(&tz)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "-".into())
}

pub(super) fn status(status: Status) -> &'static str {
    match status {
        Status::Waiting => "等待",
        Status::Running => "进行中",
        Status::Paused => "已暂停",
        Status::Failed => "失败",
        Status::Unknown => "待处理",
        Status::Done => "已完成",
        Status::Cancelled => "已取消",
        Status::Skipped => "已跳过",
    }
}
