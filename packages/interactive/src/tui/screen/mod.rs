mod lists;
mod popup;

use chrono::{DateTime, FixedOffset};
use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph, Wrap},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::app::{App, Hit, Page};
use crate::protocol::{Account, Item, Status};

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
    let mut screen = Screen {
        frame,
        color: app.color,
        emoji: app.emoji,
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
        let body = Rect::new(area.x, area.y, area.width, area.height - 3);
        if app.ready() {
            let show_nav = app.wide || app.nav;
            let main = if show_nav {
                let nav = Rect::new(body.x, body.y, 22, body.height);
                screen.navigation(nav, app);
                Rect::new(body.x + 22, body.y, body.width - 22, body.height)
            } else {
                body
            };
            screen.main(main, app);
        } else {
            screen.connection(body, app);
        }
        screen.status(area, app);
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
    emoji: bool,
    hits: Vec<(Rect, Hit)>,
}

impl Screen<'_, '_> {
    fn style(&self, color: Color) -> Style {
        if self.color {
            Style::default().fg(color)
        } else {
            Style::default()
        }
    }

    fn border(&mut self, area: Rect, title: &str, focused: bool) {
        let edge = if focused { GRAY } else { EDGE };
        let title = format!(" {title} ");
        self.frame.render_widget(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(self.style(edge))
                .title(Line::raw(title).style(self.style(FG).add_modifier(Modifier::BOLD))),
            area,
        );
    }

    fn line(&mut self, area: Rect, line: Line<'_>) {
        if area.width != 0 && area.height != 0 {
            self.frame.render_widget(line, Rect { height: 1, ..area });
        }
    }

    fn text(&mut self, area: Rect, value: &str, color: Color) {
        self.line(
            area,
            Line::styled(
                clipped(&safe(value), area.width as usize),
                self.style(color),
            ),
        );
    }

    fn paragraph(&mut self, area: Rect, value: &str, color: Color) {
        if area.width > 0 && area.height > 0 {
            let text = value.lines().map(safe).collect::<Vec<_>>().join("\n");
            self.frame.render_widget(
                Paragraph::new(text)
                    .wrap(Wrap { trim: false })
                    .style(self.style(color)),
                area,
            );
        }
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
            self.highlight(area);
        }
        self.text(area, label, if focus { FG } else { GRAY });
        self.hit(area, hit);
        area.width
    }

    fn highlight(&mut self, area: Rect) {
        let style = if self.color {
            Style::default()
                .bg(Color::Rgb(59, 59, 59))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::REVERSED)
        };
        self.frame.buffer_mut().set_style(area, style);
    }

    fn navigation(&mut self, area: Rect, app: &App) {
        self.border(area, ">cloud139", app.nav);
        self.hit(area, Hit::NavArea);
        for (index, page) in Page::ALL.iter().copied().enumerate() {
            let row = Rect::new(area.x + 1, area.y + 2 + index as u16 * 2, area.width - 2, 1);
            let selected = app.page == page;
            if selected {
                self.highlight(row);
            }
            let icon = if self.emoji {
                ["📂 ", "↑↓ ", "🔄 ", "🗑️ ", "⚙️ "][index]
            } else {
                ""
            };
            let mark = if selected { "› " } else { "  " };
            let label = format!("{mark}{icon}{}", page.title());
            self.text(row, &label, if selected { FG } else { GRAY });
            self.hit(row, Hit::Nav(page));
        }
        let capacity = Rect::new(area.x + 2, area.bottom() - 2, area.width - 4, 1);
        if let Some((used, total)) = app.quota.filter(|(_, total)| *total > 0) {
            let unit = unit_for(total);
            let label = format!(
                "{}/{} {}",
                amount(used, unit),
                amount(total, unit),
                UNITS[unit]
            );
            let cells = capacity.width.saturating_sub(width(&label) + 1);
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

    fn status(&mut self, area: Rect, app: &App) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let bottom = area.bottom() - 1;
        let action_y = bottom.saturating_sub(1);
        let notice_y = action_y.saturating_sub(1);
        let available = area.width.saturating_sub(4);
        let start = area.x + 2.min(area.width);
        let notice = Rect::new(start, notice_y, available, 1);
        self.text(notice, &app.message, if app.ready() { GRAY } else { GOLD });
        let mut right = start + available;
        for (code, text) in [
            (KeyCode::Char('q'), "q 离开"),
            (KeyCode::Char('?'), "? 帮助"),
        ] {
            right = right.saturating_sub(width(text)).max(start);
            let row = Rect::new(
                right,
                action_y,
                start.saturating_add(available).saturating_sub(right),
                1,
            );
            self.button(row, text, Hit::Key(code), false);
            right = right.saturating_sub(2).max(start);
        }
        if app.ready() && !app.wide && !app.small {
            let row = Rect::new(start, action_y, right.saturating_sub(start), 1);
            self.button(row, "m 菜单", Hit::Key(KeyCode::Char('m')), app.nav);
        }
        let active = (app.totals.waiting + app.totals.running).max(
            app.tasks
                .iter()
                .filter(|task| matches!(task.status, Status::Waiting | Status::Running))
                .count(),
        );
        let active_rules = app.rules.iter().filter(|rule| !rule.paused).count();
        if app.ready() && !app.small {
            let offset = if app.wide { 0 } else { 9 };
            let row = Rect::new(
                start + offset,
                action_y,
                right.saturating_sub(start + offset),
                1,
            );
            self.text(
                row,
                &format!("传输 {active}  ·  同步规则 {active_rules}"),
                GRAY,
            );
        }
        if !app.peer.is_empty() {
            let label = format!(
                "{} {}",
                if app.connected { "●" } else { "○" },
                safe(&app.peer)
            );
            let line = Line::from(vec![
                Span::styled(
                    label.chars().take(2).collect::<String>(),
                    self.style(if app.connected { GREEN } else { GRAY }),
                ),
                Span::styled(safe(&app.peer), self.style(GRAY)),
            ]);
            self.line(Rect::new(start, bottom, available, 1), line);
        }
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
        let qr_height = lines.len() as u16;
        let qr_width = lines.first().map_or(0, |line| width(line));
        // 最外侧静区仅在屏幕高度不足时由白色画布补齐。
        let room = controls.y.saturating_sub(row.y + 1);
        let vertical_pad = usize::from(qr_height > room) * 2;
        if qr_height.saturating_sub((vertical_pad * 2) as u16) > room || qr_width + 4 > area.width {
            self.center(
                Rect::new(area.x, row.y + 1, area.width, room),
                "请放大窗口以显示二维码",
                GOLD,
            );
            return;
        }
        let x = area.x + (area.width - qr_width) / 2;
        let visible = lines.len() - vertical_pad * 2;
        let y = row.y + 1 + (room - visible as u16) / 2;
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
