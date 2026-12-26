use crate::presentation::console::{icon, try_stdout_text};
use ratatui::{
    Frame, Terminal, TerminalOptions, Viewport,
    backend::{Backend, ClearType, CrosstermBackend},
    layout::{Rect, Size},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Padding, Paragraph},
};
use std::{
    io::{self, Stdout, Write},
    net::SocketAddr,
};

type Inline = Terminal<CrosstermBackend<Stdout>>;

pub(super) struct Panel<'a> {
    terminal: Inline,
    size: Size,
    ready: Ready<'a>,
    count_only: bool,
    count: usize,
}

struct Ready<'a> {
    address: SocketAddr,
    command: &'a str,
    color: bool,
}

impl<'a> Panel<'a> {
    pub(super) fn start(address: SocketAddr, command: &'a str) -> io::Result<Option<Self>> {
        let ready = Ready {
            address,
            command,
            color: console::colors_enabled()
                && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()),
        };
        let size = CrosstermBackend::new(io::stdout())
            .size()
            .unwrap_or_default();
        let height = ready.height(size);
        let count_only = height.is_none();
        let terminal = height.and_then(|h| inline(h).ok());
        let terminal = if let Some(terminal) = terminal {
            terminal
        } else {
            // 命令超出整屏时单独打印，让终端保留完整命令，再在下方刷新计数。
            try_stdout_text(|out, _| ready.write_startup(out))?;
            if !count_only || !ready.count_fits(size) {
                return Ok(None);
            }
            let Ok(terminal) = inline(2) else {
                return Ok(None);
            };
            terminal
        };
        let mut panel = Self {
            terminal,
            size,
            ready,
            count_only,
            count: 0,
        };
        panel.draw(true)?;
        Ok(Some(panel))
    }

    pub(super) fn update(&mut self, count: usize) -> io::Result<()> {
        let size = self.terminal.size()?;
        let resized = size != self.size;
        if resized {
            // 收窄时默认的内联自动缩放会清屏。只从旧面板起点清理，保留上方输出。
            let height = if self.count_only {
                self.ready.count_fits(size).then_some(2)
            } else {
                self.ready.height(size)
            };
            let Some(height) = height else {
                self.size = Size::default();
                return Ok(());
            };
            let origin = self.terminal.get_frame().area().as_position();
            self.terminal.set_cursor_position(origin)?;
            self.terminal
                .backend_mut()
                .clear_region(ClearType::AfterCursor)?;
            self.terminal = inline(height)?;
            self.size = size;
        } else if count == self.count {
            return Ok(());
        }
        self.count = count;
        self.draw(resized)
    }

    fn draw(&mut self, full: bool) -> io::Result<()> {
        let mut print_command = false;
        let frame = self.terminal.draw(|frame| {
            let area = frame.area();
            if self.count_only {
                frame.render_widget(self.ready.sessions(self.count), area);
            } else {
                let framed = self.ready.render(frame, self.count);
                print_command = full && !framed;
            }
            let y = if print_command {
                area.y + 5
            } else {
                area.bottom() - 1
            };
            frame.set_cursor_position((area.x, y));
        })?;
        if print_command {
            // 窄屏让终端自然折行，不在命令中插入换行、缩进或边框字符。
            let end = frame.area.bottom() - 1;
            let backend = self.terminal.backend_mut();
            write!(backend, "{}", self.ready.command)?;
            backend.set_cursor_position((0, end))?;
            Backend::flush(backend)?;
        }
        Ok(())
    }
}

fn inline(height: u16) -> io::Result<Inline> {
    Terminal::with_options(
        CrosstermBackend::new(io::stdout()),
        TerminalOptions {
            viewport: Viewport::Inline(height),
        },
    )
}

impl Ready<'_> {
    fn write_startup(&self, out: &mut dyn Write) -> io::Result<()> {
        writeln!(out, "{}Cloud139 服务端已启动", icon("✅ "))?;
        writeln!(out, "{}已启动，正在监听 {}", icon("📡 "), self.address)?;
        writeln!(out, "{}执行以下命令连接：", icon("💻 "))?;
        writeln!(out, "{}", self.command)
    }

    fn count_fits(&self, size: Size) -> bool {
        size.height >= 2 && usize::from(size.width) >= self.sessions(99).width()
    }

    fn height(&self, size: Size) -> Option<u16> {
        let columns = usize::from(size.width);
        if columns < self.listener().width() || !self.count_fits(size) {
            return None;
        }
        // 五行说明、自然折行后的命令和末尾光标行。宽屏还需容纳上下边框。
        let height = 8.max(6 + Line::raw(self.command).width().div_ceil(columns));
        (height <= usize::from(size.height)).then_some(height as u16)
    }

    fn style(&self, color: Color) -> Style {
        if self.color {
            Style::default().fg(color)
        } else {
            Style::default()
        }
    }

    fn listener(&self) -> Line<'static> {
        Line::from(vec![
            Span::raw(format!("{}已启动，正在监听 ", icon("📡 "))),
            Span::styled(self.address.to_string(), self.style(Color::Cyan).bold()),
        ])
    }

    fn sessions(&self, count: usize) -> Line<'static> {
        let color = if count == 0 {
            Color::DarkGray
        } else {
            Color::LightGreen
        };
        Line::from(vec![
            Span::raw(format!("{}当前客户端会话数：", icon("👥 "))),
            Span::styled(count.to_string(), self.style(color)),
        ])
    }

    fn command_line(&self) -> Line<'_> {
        // 保留服务端为特殊令牌生成的引号和分隔符。
        let Some((address, token)) = self
            .command
            .strip_prefix("cloud139 interactive --connect ")
            .and_then(|s| s.split_once(" --token"))
        else {
            return Line::raw(self.command);
        };
        let line = Line::from(vec![
            Span::styled("▎ ", self.style(Color::LightCyan)),
            Span::styled("cloud139", self.style(Color::LightGreen).bold()),
            Span::styled(" interactive ", self.style(Color::White)),
            Span::styled("--connect ", self.style(Color::LightMagenta)),
            Span::styled(address, self.style(Color::LightCyan)),
            Span::styled(" --token", self.style(Color::LightMagenta)),
            Span::styled(token, self.style(Color::LightYellow)),
            Span::raw(" "),
        ]);
        if self.color {
            line.bg(Color::Rgb(34, 45, 60))
        } else {
            line
        }
    }

    fn render(&self, frame: &mut Frame<'_>, count: usize) -> bool {
        let area = frame.area();
        let title = format!("{}Cloud139 服务端已启动", icon("✅ "));
        let heading = self.style(Color::Green).bold();
        let command = self.command_line();
        let width = command.width() + 4;
        let framed = width <= usize::from(area.width);
        let mut rows = vec![
            self.listener(),
            self.sessions(count),
            Line::default(),
            Line::styled(
                format!("{}执行以下命令连接：", icon("💻 ")),
                self.style(Color::DarkGray),
            ),
        ];
        if framed {
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(self.style(Color::DarkGray))
                .title(Line::from(vec![
                    Span::styled("─", self.style(Color::DarkGray)),
                    Span::styled(format!(" {title} "), heading),
                ]))
                .padding(Padding::horizontal(1));
            rows.push(command);
            frame.render_widget(
                Paragraph::new(rows).block(block),
                Rect::new(area.x, area.y, width as u16, 7),
            );
        } else {
            rows.insert(0, Line::styled(title, heading));
            frame.render_widget(Paragraph::new(rows), area);
        }
        framed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn framed_count_changes_without_touching_the_command() -> anyhow::Result<()> {
        let command = "cloud139 interactive --connect [::1]:12345 --token='-示例 --token test'";
        let ready = Ready {
            address: "[::]:12345".parse().unwrap(),
            command,
            color: true,
        };
        let mut terminal = Terminal::with_options(
            TestBackend::new(120, 24),
            TerminalOptions {
                viewport: Viewport::Inline(8),
            },
        )?;
        let mut original = None;
        for count in [0, 12, 1, 0] {
            terminal.draw(|frame| assert!(ready.render(frame, count)))?;
            let buf = terminal.backend().buffer();
            let row = |y: u16| -> String {
                let mut text = String::new();
                let mut x = 0;
                while x < buf.area.width {
                    let symbol = buf[(x, y)].symbol();
                    text.push_str(symbol);
                    x += Line::raw(symbol).width().max(1) as u16;
                }
                text.trim_end().to_owned()
            };
            assert!(row(0).starts_with("╭─ "));
            assert!(row(1).contains("已启动，正在监听 [::]:12345"));
            assert!(row(2).contains(&format!("当前客户端会话数：{count} ")));
            let x = 2 + ready.sessions(0).width() as u16 - 1;
            assert_eq!(
                buf[(x, 2)].fg,
                if count == 0 {
                    Color::DarkGray
                } else {
                    Color::LightGreen
                }
            );
            assert!(row(4).contains("执行以下命令连接："));
            assert!(row(5).contains(&format!("▎ {command} ")));
            assert_eq!(buf[(2, 5)].bg, Color::Rgb(34, 45, 60));
            if let Some(before) = &original {
                assert!(buf.diff(before).iter().all(|(_, y, _)| *y == 2));
            }
            original = Some(buf.clone());
        }
        Ok(())
    }

    #[test]
    fn narrow_panel_reserves_room_for_the_full_command() {
        let command = format!(
            "cloud139 interactive --connect 127.0.0.1:12345 --token {}",
            "a".repeat(140)
        );
        let ready = Ready {
            address: "127.0.0.1:12345".parse().unwrap(),
            command: &command,
            color: false,
        };
        assert_eq!(ready.height(Size::new(80, 24)), Some(9));
        assert_eq!(ready.height(Size::new(80, 8)), None);
        assert_eq!(ready.height(Size::new(0, 0)), None);
    }

    #[test]
    fn oversized_command_remains_copyable_above_standalone_count() {
        let command = format!(
            "cloud139 interactive --connect 127.0.0.1:12345 --token {}",
            "a".repeat(4096)
        );
        let ready = Ready {
            address: "127.0.0.1:12345".parse().unwrap(),
            command: &command,
            color: false,
        };
        let size = Size::new(80, 24);
        assert_eq!(ready.height(size), None);
        assert!(ready.count_fits(size));
        let mut out = Vec::new();
        ready.write_startup(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().last(), Some(command.as_str()));
        assert_eq!(text.matches(&command).count(), 1);
    }
}
