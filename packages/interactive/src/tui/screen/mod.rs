mod actions;
mod background;
mod check;
mod conflict;
mod details;
mod exit;
mod files;
mod form;
mod lists;
mod login;
mod modal;
mod picker;
mod popup;
mod review;
mod rule_editor;
mod share;
mod status_bar;
mod transfers;

use chrono::{DateTime, FixedOffset};
use crossterm::event::KeyCode;
use ratatui::{
    Frame, Terminal,
    backend::Backend,
    layout::{Alignment, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::app::{App, Hit, NavItem, Page};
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

pub(super) fn draw<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<(), B::Error> {
    let mut hidden_cursor = None;
    terminal.draw(|frame| hidden_cursor = draw_frame(frame, app))?;
    // Frame 设置位置会同时显示光标。绘制后仅移动隐藏光标，给输入法候选窗保留定位点。
    if let Some(position) = hidden_cursor {
        terminal.set_cursor_position(position)?;
    }
    Ok(())
}

fn draw_frame(frame: &mut Frame<'_>, app: &mut App) -> Option<Position> {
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
        hidden_cursor: None,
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
        } else if app.dialogs.is_empty() {
            screen.connection(Rect::new(1, 1, area.width - 2, area.height - 4), app);
        }
        if !app.connected {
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
    if let Some(panel) = &mut app.share
        && panel.modal()
    {
        screen.hits.clear();
        if !app.small {
            screen.share(area, panel)
        }
    }
    app.hits = screen.hits;
    screen.hidden_cursor
}

struct Screen<'a, 'b> {
    frame: &'a mut Frame<'b>,
    hidden_cursor: Option<Position>,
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
        for (index, item) in app.nav_rows().enumerate() {
            let y = area.y + 2 + index as u16 * (1 + self.row_gap);
            self.nav_row(Rect::new(area.x + 1, y, area.width - 2, 1), item, app);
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

    fn nav_row(&mut self, row: Rect, item: NavItem, app: &App) {
        let active = app.current_nav() == item;
        if active {
            self.highlight(row);
            if app.nav {
                self.text(row, "›", STRONG);
            }
        }
        let (label, icon, hit) = match item {
            NavItem::More => (
                if app.more_open {
                    "更多 ▾"
                } else {
                    "更多 ▸"
                },
                "⋯",
                Hit::More,
            ),
            NavItem::Page(page) => (
                page.title(),
                match page {
                    Page::Files => "📂",
                    Page::Transfers => "↑↓",
                    Page::Sync => "🔄",
                    Page::Trash => "🗑️",
                    Page::Settings => "⚙️",
                    Page::Shares => "",
                },
                Hit::Nav(page),
            ),
        };
        let child = item == NavItem::Page(Page::Shares);
        let mut x = row.x + 1;
        if self.emoji {
            self.text(Rect::new(x, row.y, 2, 1), icon, GRAY);
            x += 3;
        }
        if child {
            x += 2;
        }
        self.text(
            Rect::new(x, row.y, row.right() - x - 2, 1),
            label,
            if active { STRONG } else { GRAY },
        );
        let badge = match item {
            NavItem::Page(Page::Transfers) if app.wide && status_bar::active(app) > 0 => {
                Some(status_bar::active(app).min(999).to_string())
            }
            NavItem::Page(Page::Sync) if app.wide => {
                let n: usize = app.rules.iter().map(|r| r.issues).sum();
                (n > 0).then(|| format!("! {}", n.min(999)))
            }
            _ => None,
        };
        self.right(
            row.right() - 1,
            row.y,
            &badge
                .or_else(|| item.shortcut().map(|c| c.to_string()))
                .unwrap_or_default(),
            if item == NavItem::Page(Page::Sync) && app.rules.iter().any(|r| r.issues > 0) {
                GOLD
            } else {
                GRAY
            },
        );
        self.hit(row, hit);
    }

    fn right(&mut self, end: u16, y: u16, text: &str, color: Color) {
        let w = width(text);
        self.text(Rect::new(end.saturating_sub(w), y, w, 1), text, color);
    }

    fn evidence_hint(&self, local: bool) -> String {
        let icon = if self.emoji { "💡 " } else { "" };
        let host = if local { "" } else { "在服务主机" };
        format!("{icon}先核实结果并备份，必要时{host}运行 cloud139 clean")
    }

    fn connection(&mut self, area: Rect, app: &App) {
        let title = if app.account.records_unavailable() {
            "运行数据"
        } else if app.connected {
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
        if let Account::Invalid(reason) = &app.account {
            if reason == crate::protocol::INVALID_DEFAULT_CONFIG
                || app.account.records_unavailable()
            {
                let y = area.y + area.height / 2;
                let row = |y| Rect::new(area.x + 1, y, area.width - 2, 1);
                let icon = if self.emoji { "💡 " } else { "" };
                if app.account.records_unavailable() {
                    self.center(row(y - 2), reason, RED);
                    let action = if app.local {
                        "退出后先保留原库，尝试从备份恢复"
                    } else {
                        "停服后在服务主机保留原库，尝试从备份恢复"
                    };
                    self.center(row(y), &format!("{icon}提示  {action}"), GOLD);
                    self.center(row(y + 1), "无法恢复时再运行 cloud139 clean", GOLD);
                    self.center(
                        row(y + 2),
                        "清理会删除所有实例的任务记录、同步规则和基线",
                        GRAY,
                    );
                    return;
                }
                self.center(row(y - 2), "登录配置格式或编码错误", RED);
                let action = if app.local {
                    "退出后尝试运行 cloud139 clean"
                } else {
                    "停服后在服务主机运行 cloud139 clean"
                };
                self.center(row(y), &format!("{icon}提示  {action}"), GOLD);
                self.center(row(y + 1), "仅删除损坏的配置文件后重新登录", GOLD);
                return;
            }
            let message = if reason == crate::protocol::VERIFYING_ACCOUNT {
                crate::protocol::VERIFYING_ACCOUNT
            } else {
                "配置无法读取"
            };
            self.center(area, message, GRAY);
            return;
        }
        let y = area.y + area.height / 2;
        let x = area.x + (area.width - 30) / 2;
        self.button(
            Rect::new(x, y, 14, 1),
            "r 扫码登录",
            Hit::Key(KeyCode::Char('r')),
            false,
        );
        self.button(
            Rect::new(x + 16, y, 14, 1),
            "F8 Token 登录",
            Hit::Key(KeyCode::F(8)),
            false,
        );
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
        Status::Deferred => "暂缓",
        Status::Skipped => "已跳过",
    }
}
