//! 扫码登录面板。交互终端直接绘制组件，命令行将同一组行写入终端。
mod layout;
mod qr;
mod state;

use layout::Layout;
pub use qr::Codes;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::Widget,
};
pub use state::ScanState;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Interactive,
    Command,
    Minimal,
}

pub struct LoginPanel<'a> {
    lines: Vec<Line<'a>>,
    controls: Option<Rect>,
}

fn centered<'a>(width: usize, span: Span<'a>) -> Line<'a> {
    let gap = width.saturating_sub(span.width() + 2);
    Line::from(vec![
        Span::styled("│", Color::DarkGray),
        Span::raw(" ".repeat(gap / 2)),
        span,
        Span::raw(" ".repeat(gap - gap / 2)),
        Span::styled("│", Color::DarkGray),
    ])
}

fn qr_row(line: &str) -> Span<'_> {
    Span::styled(line, Style::new().fg(Color::Black).bg(Color::White))
}

impl<'a> LoginPanel<'a> {
    /// 空间不足时不裁切二维码。调用方可提示放大窗口，或在缩放后重绘。
    pub fn new(
        state: &'a ScanState,
        cols: u16,
        rows: u16,
        mode: Mode,
        title: &str,
    ) -> Option<Self> {
        let cols = usize::from(cols);
        let rows = usize::from(rows);
        let layout = layout::choose(state, cols, rows, mode)?;
        let interactive = mode == Mode::Interactive;
        let stacked = matches!(layout, Layout::Stacked(_));
        let mut lines = Vec::new();
        let mut controls = None;
        let width = match layout {
            Layout::Minimal(code) => {
                lines.push(Line::raw("移动云盘 App 或微信扫码 · 5 分钟内确认"));
                lines.extend(code.rows.iter().map(|s| Line::from(qr_row(s))));
                return Some(Self { lines, controls });
            }
            Layout::Beside(code) => (cols - code.width - 1).min(34),
            Layout::Stacked(code) => cols.min(62.max(code.width + 4)),
            Layout::Message if mode == Mode::Minimal => {
                return Some(Self {
                    lines: vec![Line::raw(state.message())],
                    controls,
                });
            }
            Layout::Message => cols.min(62),
        };
        let side = matches!(layout, Layout::Beside(_));
        let rule = width.checked_sub(title.width() + 5)?;
        lines.push(Line::from(vec![
            Span::styled("╭─ ", Color::DarkGray),
            Span::styled(title.to_owned(), Color::Cyan),
            Span::styled(format!(" {}╮", "─".repeat(rule)), Color::DarkGray),
        ]));
        let row = |span| centered(width, span);
        let note = |value| row(Span::styled(value, Color::DarkGray));
        match layout {
            Layout::Stacked(code) => {
                let extra = rows > code.rows.len() + if interactive { 6 } else { 4 };
                lines.push(row(Span::raw(if extra {
                    "使用中国移动云盘 App 或微信扫码"
                } else {
                    "移动云盘 App 或微信扫码 · 5 分钟内确认"
                })));
                lines.extend(code.rows.iter().map(|s| row(qr_row(s))));
                if extra {
                    lines.push(note("5 分钟内在手机上确认 · 请勿分享二维码"));
                }
            }
            Layout::Beside(_) => {
                lines.extend([
                    row(Span::raw("中国移动云盘 App 或微信")),
                    row(Span::raw("扫描左侧二维码")),
                    note("5 分钟内在手机上确认"),
                    note("请勿分享二维码"),
                    row(Span::raw("")),
                ]);
            }
            Layout::Message => lines.push(row(Span::raw(""))),
            Layout::Minimal(_) => unreachable!(),
        }
        let ink = if matches!(state, ScanState::Failed(_)) {
            Color::Yellow
        } else {
            Color::Cyan
        };
        lines.push(row(Span::styled(state.message(), ink)));
        if interactive {
            lines.push(row(Span::styled("─".repeat(width - 4), Color::DarkGray)));
            let count = if side { 3 } else { 1 };
            controls = Some(Rect::new(2, lines.len() as u16, width as u16 - 4, count));
            lines.extend((0..count).map(|_| row(Span::raw(""))));
        } else if !stacked {
            lines.push(row(Span::raw("")));
        }
        lines.push(Line::from(Span::styled(
            format!("╰{}╯", "─".repeat(width - 2)),
            Color::DarkGray,
        )));
        if let Layout::Beside(code) = layout {
            let top = code.rows.len().checked_sub(lines.len())? / 2;
            if let Some(rect) = &mut controls {
                rect.x += code.width as u16 + 1;
                rect.y += top as u16;
            }
            let mut details = lines.into_iter();
            lines = code
                .rows
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let mut line = Line::from(qr_row(s));
                    if i >= top
                        && let Some(detail) = details.next()
                    {
                        line.push_span(" ");
                        line.spans.extend(detail.spans);
                    }
                    line
                })
                .collect();
        }
        (lines.len() <= rows && lines.iter().all(|l| l.width() <= cols))
            .then_some(Self { lines, controls })
    }

    pub(crate) fn monochrome(&mut self) {
        for line in &mut self.lines {
            for span in &mut line.spans {
                span.style = if span.style.bg == Some(Color::White) {
                    Style::new().add_modifier(ratatui::style::Modifier::REVERSED)
                } else {
                    Style::default()
                };
            }
        }
    }

    pub fn lines(&self) -> &[Line<'a>] {
        &self.lines
    }

    pub(crate) fn bounds(&self, area: Rect) -> Rect {
        let width = self.lines.iter().map(Line::width).max().unwrap_or(0) as u16;
        let height = self.lines.len() as u16;
        Rect::new(
            area.x + area.width.saturating_sub(width) / 2,
            area.y + area.height.saturating_sub(height) / 2,
            width,
            height,
        )
    }

    pub(crate) fn controls(&self, bounds: Rect) -> Option<Rect> {
        self.controls
            .map(|r| Rect::new(r.x + bounds.x, r.y + bounds.y, r.width, r.height))
    }
}

impl Widget for &LoginPanel<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        for (y, line) in (area.y..area.bottom()).zip(&self.lines) {
            line.render(Rect::new(area.x, y, area.width, 1), buf);
        }
    }
}
