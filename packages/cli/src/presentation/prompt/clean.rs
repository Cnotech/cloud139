//! 只在标准错误显示本地恢复选择器。确认页只读，执行前先还原终端。
use crate::{
    error::CommandExit,
    presentation::{
        console::{format_size, icon, visible},
        progress::display::{message_bar, use_color},
    },
};
use cloud139_interactive::clean::{Item, Kind};
use ratatui::{
    Terminal, TerminalOptions, Viewport,
    backend::CrosstermBackend,
    crossterm::{
        cursor,
        event::{
            self, Event, KeyCode as Key, KeyEventKind, KeyModifiers as Mod, MouseButton,
            MouseEventKind,
        },
        execute, terminal,
    },
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Paragraph},
};
use std::io::{self, Write};

fn path(item: &Item) -> String {
    visible(&cloud139::display_native_path(item.path()).to_string()).into_owned()
}
fn label(item: &Item) -> &'static str {
    match item.kind() {
        Kind::Instances => "应用运行数据",
        Kind::Current => "当前目录配置",
        Kind::User => "用户目录配置",
    }
}
/// 递归删除目录时无法准确获知字节进度，只报告已确认清单中的当前位置。
pub(crate) fn progress(item: &Item, index: usize, total: usize) -> indicatif::ProgressBar {
    let bar = message_bar();
    bar.set_message(format!("正在清理 {} · {index}/{total}", label(item)));
    bar
}

fn risks(items: &[Item], selected: &[bool]) -> Vec<&'static str> {
    let mut messages = Vec::new();
    let chosen = |kind| {
        items
            .iter()
            .zip(selected)
            .any(|(i, on)| *on && i.kind() == kind)
    };
    if chosen(Kind::Instances) {
        messages.push("将移除所有实例的传输记录、同步规则及基线。");
    }
    if chosen(Kind::Current) || chosen(Kind::User) {
        messages.push("删除登录配置后可能需要重新登录。");
    }
    messages
}

pub(crate) fn select(items: &[Item]) -> anyhow::Result<Option<Vec<bool>>> {
    let mut selected = items
        .iter()
        .map(|i| i.kind() == Kind::Instances && i.blocked.is_none())
        .collect::<Vec<_>>();
    if std::env::var("TERM").as_deref() != Ok("dumb")
        && let Ok((w, h)) = terminal::size()
        && w >= 56
        && h >= 20
        && terminal::enable_raw_mode().is_ok()
    {
        let _restore = Restore;
        if let Ok(mut panel) = Terminal::with_options(
            CrosstermBackend::new(io::stderr()),
            TerminalOptions {
                viewport: Viewport::Inline(h.min(24)),
            },
        ) {
            execute!(
                io::stderr(),
                event::EnableMouseCapture,
                event::EnableBracketedPaste
            )?;
            let result = choose(&mut panel, items, &mut selected);
            panel.clear()?;
            if let Some(submit) = result? {
                return Ok(submit.then_some(selected));
            }
        }
    }
    ask_lines(items, selected)
}

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = execute!(
            io::stderr(),
            event::DisableBracketedPaste,
            event::DisableMouseCapture,
            cursor::Show
        );
        let _ = terminal::disable_raw_mode();
    }
}

fn ask_lines(items: &[Item], mut selected: Vec<bool>) -> anyhow::Result<Option<Vec<bool>>> {
    fn ask(prompt: &str, default: bool) -> io::Result<bool> {
        loop {
            eprint!("{prompt} {} ", if default { "[Y/n]" } else { "[y/N]" });
            io::stderr().flush()?;
            let mut line = String::new();
            if io::stdin().read_line(&mut line)? == 0 {
                return Ok(false);
            }
            match line.trim().to_ascii_lowercase().as_str() {
                "" => return Ok(default),
                "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => eprintln!("请输入 y 或 n。"),
            }
        }
    }
    eprintln!("清理本地数据");
    for (item, on) in items.iter().zip(&mut selected) {
        eprintln!("{}  {}", label(item), path(item));
        if let Some(reason) = &item.blocked {
            eprintln!("已跳过 · {}", visible(reason));
            continue;
        }
        *on = ask("选择此项？", *on)?;
    }
    if !selected.contains(&true) {
        return Ok(None);
    }
    eprintln!("将永久删除以下本地数据");
    for (item, on) in items.iter().zip(&selected) {
        if *on {
            eprintln!("  {}", path(item));
        }
    }
    for risk in risks(items, &selected) {
        eprintln!("{risk}");
    }
    Ok(ask("确认清理？", false)?.then_some(selected))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Row(usize),
    Back,
    Submit,
}

struct Page {
    lines: Vec<Line<'static>>,
    hits: Vec<(Rect, Focus)>,
    width: u16,
    colors: bool,
}
impl Page {
    fn push(&mut self, value: impl Into<String>, color: Color, highlight: bool) {
        let mut style = Style::default();
        if self.colors {
            style = style.fg(color);
        }
        if highlight {
            style = style.add_modifier(Modifier::REVERSED);
        }
        self.lines.push(Line::styled(value.into(), style));
    }
    fn wrap(&mut self, text: &str, indent: &str, color: Color) {
        let mut line = indent.to_string();
        let mut used = indent.len();
        for ch in text.chars() {
            let width = console::measure_text_width(ch.encode_utf8(&mut [0; 4]));
            if used + width > self.width as usize {
                self.push(line, color, false);
                line = indent.to_string();
                used = indent.len();
            }
            line.push(ch);
            used += width;
        }
        self.push(line, color, false);
    }
    fn new(items: &[Item], chosen: &[bool], focus: Focus, confirm: bool, width: u16) -> Self {
        let mut p = Page {
            lines: vec![],
            hits: vec![],
            width,
            colors: use_color(),
        };
        let mut group = None;
        let mut total = Some(0u64);
        let mut count = 0;
        for (index, (item, on)) in items.iter().zip(chosen).enumerate() {
            if !on && confirm {
                continue;
            }
            let data = item.kind() == Kind::Instances;
            if *on {
                count += 1;
                total = total.and_then(|n| n.checked_add(item.size?));
            }
            if !confirm && group != Some(data) {
                if group.is_some() {
                    p.push("", Color::Reset, false);
                }
                group = Some(data);
                p.push(
                    if data { "运行数据" } else { "配置文件" },
                    Color::Cyan,
                    false,
                );
            }
            let first = p.lines.len() as u16;
            let marker = if confirm {
                ""
            } else if item.blocked.is_some() {
                "[-] "
            } else if *on {
                "[✓] "
            } else {
                "[ ] "
            };
            let current = focus == Focus::Row(index);
            let symbol = if data { icon("📁 ") } else { icon("📄 ") };
            let title = format!(
                "{} {marker}{symbol}{}",
                if current { "›" } else { " " },
                label(item)
            );
            let size = item
                .size
                .map(format_size)
                .unwrap_or_else(|| "大小未知".into());
            let gap = (width as usize).saturating_sub(
                console::measure_text_width(&title) + console::measure_text_width(&size),
            );
            p.push(
                format!("{title}{}{size}", " ".repeat(gap)),
                if data { Color::Blue } else { Color::Reset },
                current,
            );
            p.wrap(&path(item), "      ", Color::DarkGray);
            if let Some(reason) = &item.blocked {
                p.wrap(&visible(reason), "      ", Color::Yellow);
            } else if !confirm {
                p.hits.push((
                    Rect::new(0, first, width, p.lines.len() as u16 - first),
                    Focus::Row(index),
                ));
            }
        }
        p.push("─".repeat(width as usize), Color::DarkGray, false);
        if count == 0 {
            p.push("请选择要清理的内容", Color::DarkGray, false);
        } else {
            let size = total.map_or_else(
                || "大小未知".into(),
                |n| format!("预计释放 {}", format_size(n)),
            );
            let label = if confirm {
                "将永久删除"
            } else {
                "已选择"
            };
            p.push(format!("{label} {count} 项 · {size}"), Color::Reset, false);
        }
        for risk in risks(items, chosen) {
            p.push(format!("⚠ {risk}"), Color::Yellow, false);
        }
        if confirm {
            p.push(
                "清理无法撤销，云端文件及本地同步文件不受影响。",
                Color::Red,
                false,
            );
        } else {
            p.push("↑↓ 移动    Space 勾选    Tab 切换", Color::DarkGray, false);
        }
        p
    }

    fn buttons(&mut self, focus: Focus, confirm: bool, enabled: bool) {
        let back = if confirm {
            " Esc 返回 "
        } else {
            " Esc 取消 "
        };
        let submit = if confirm {
            " y 确认清理 "
        } else {
            " F9 下一步 "
        };
        let left = console::measure_text_width(back) as u16;
        let right = self.width - console::measure_text_width(submit) as u16;
        let y = self.lines.len() as u16;
        self.hits.push((Rect::new(0, y, left, 1), Focus::Back));
        if enabled {
            self.hits
                .push((Rect::new(right, y, self.width - right, 1), Focus::Submit));
        }
        let style = |active, ink| {
            let mut style = Style::default();
            if self.colors {
                style = style.fg(ink);
            }
            if active {
                style = style.add_modifier(Modifier::REVERSED);
            }
            style
        };
        let ink = if !enabled {
            Color::DarkGray
        } else if confirm {
            Color::Red
        } else {
            Color::Green
        };
        self.lines.push(Line::from(vec![
            ratatui::text::Span::styled(back, style(focus == Focus::Back, Color::Reset)),
            " ".repeat((right - left) as usize).into(),
            ratatui::text::Span::styled(submit, style(focus == Focus::Submit, ink)),
        ]));
    }
}

// None 表示剩余空间放不下完整清单，改用逐行确认。
fn choose(
    panel: &mut Terminal<CrosstermBackend<io::Stderr>>,
    items: &[Item],
    chosen: &mut [bool],
) -> anyhow::Result<Option<bool>> {
    let rows: Vec<_> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.blocked.is_none())
        .map(|(i, _)| i)
        .collect();
    let mut row = 0;
    let mut confirm = false;
    let mut previous_submit = None;
    let mut focus = Focus::Row(rows[row]);
    loop {
        panel.autoresize()?;
        let mut area = panel.get_frame().area();
        if area.width < 56 || area.height < 10 {
            return Ok(None);
        }
        let enabled = chosen.contains(&true);
        let mut page = Page::new(items, chosen, focus, confirm, area.width - 6);
        // 清单较短时收起多余空白。
        area.height = area.height.min((page.lines.len() + 6) as u16);
        let inner = area.inner(ratatui::layout::Margin {
            horizontal: 3,
            vertical: 2,
        });
        if page.lines.len() >= inner.height as usize {
            return Ok(None);
        }
        page.lines
            .resize(inner.height as usize - 1, Line::default());
        page.buttons(focus, confirm, enabled);
        panel.draw(|frame| {
            let title = if confirm {
                "确认清理"
            } else {
                "清理本地数据"
            };
            let mark = if confirm {
                icon("🗑️ ")
            } else {
                icon("🧹 ")
            };
            frame.render_widget(
                Block::bordered()
                    .border_type(ratatui::widgets::BorderType::Rounded)
                    .title(format!(" {mark}{title} ")),
                area,
            );
            frame.render_widget(Paragraph::new(page.lines), inner);
        })?;
        let action = match event::read()? {
            Event::Mouse(m)
                if m.kind == MouseEventKind::Down(MouseButton::Left)
                    && inner.contains((m.column, m.row).into()) =>
            {
                // 两页的主按钮可能重叠，防止双击「下一步」直接执行。
                if confirm
                    && previous_submit.is_some_and(|(pos, time): (_, std::time::Instant)| {
                        pos == (m.column, m.row)
                            && time.elapsed() < std::time::Duration::from_millis(500)
                    })
                {
                    continue;
                }
                previous_submit = Some(((m.column, m.row), std::time::Instant::now()));
                let pos = (m.column - inner.x, m.row - inner.y).into();
                page.hits
                    .iter()
                    .find(|(r, _)| r.contains(pos))
                    .map(|(_, f)| *f)
            }
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                if k.code == Key::Char('c') && k.modifiers == Mod::CONTROL {
                    return Err(CommandExit::new(130, "操作已中断").into());
                }
                if !k.modifiers.is_empty() && k.code != Key::BackTab {
                    continue;
                }
                match k.code {
                    Key::Esc => Some(Focus::Back),
                    Key::Char('y') if confirm => Some(Focus::Submit),
                    Key::F(9) if !confirm && enabled => Some(Focus::Submit),
                    Key::Enter if !matches!(focus, Focus::Row(_)) => Some(focus),
                    Key::Char(' ') if !confirm && matches!(focus, Focus::Row(_)) => Some(focus),
                    Key::Up | Key::Down if !confirm => {
                        if matches!(focus, Focus::Row(_)) {
                            row = if k.code == Key::Up {
                                row.saturating_sub(1)
                            } else {
                                (row + 1).min(rows.len() - 1)
                            };
                        }
                        focus = Focus::Row(rows[row]);
                        None
                    }
                    Key::Tab | Key::BackTab | Key::Left | Key::Right => {
                        let mut order = Vec::new();
                        if !confirm {
                            order.push(Focus::Row(rows[row]));
                        }
                        order.push(Focus::Back);
                        if enabled {
                            order.push(Focus::Submit);
                        }
                        let i = order.iter().position(|&v| v == focus).unwrap_or(0);
                        let delta = if matches!(k.code, Key::Left | Key::BackTab) {
                            order.len() - 1
                        } else {
                            1
                        };
                        focus = order[(i + delta) % order.len()];
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        match action {
            Some(Focus::Row(i)) => {
                row = rows.iter().position(|&v| v == i).unwrap();
                chosen[i] = !chosen[i];
                focus = Focus::Row(i);
            }
            Some(Focus::Back) if confirm => {
                confirm = false;
                focus = Focus::Row(rows[row]);
            }
            Some(Focus::Back) => return Ok(Some(false)),
            Some(Focus::Submit) if confirm => return Ok(Some(true)),
            Some(Focus::Submit) => {
                confirm = true;
                focus = Focus::Back;
            }
            None => {}
        }
    }
}
