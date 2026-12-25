//! 终端只刷新一个传输框。并发任务共用统计，日志输出时暂停重绘。
use crate::cli::OutputFormat;
use crate::presentation::console::{compact_icon, format_size, icon, visible};
use console::{Term, measure_text_width as width};
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use std::io::IsTerminal;
use std::sync::OnceLock;
use std::time::Duration;

static PROGRESS: OnceLock<MultiProgress> = OnceLock::new();
const FRAME_MIN_COLUMNS: usize = 28;

pub(crate) fn suspend(output: impl FnOnce()) {
    match PROGRESS.get() {
        Some(progress) => progress.suspend(output),
        None => output(),
    }
}

/// 临时状态共用同一绘制目标，日志写入时由 suspend 协调重绘。
pub(in crate::presentation) fn message_bar() -> ProgressBar {
    let bar = ProgressBar::new_spinner()
        .with_style(ProgressStyle::with_template("{msg}").expect("固定进度模板"));
    PROGRESS.get_or_init(MultiProgress::new).add(bar)
}

pub(in crate::presentation) fn use_color() -> bool {
    console::colors_enabled_stderr() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
}

pub(super) struct Display {
    bar: Option<ProgressBar>,
    upload: bool,
    tick: usize,
    last_size: Option<(u16, u16)>,
}

pub(super) struct Frame<'a> {
    pub path: &'a str,
    pub position: u64,
    pub total: Option<u64>,
    pub elapsed: Duration,
    pub waiting: bool,
    pub batch: Option<(usize, usize)>,
    pub current_only: bool,
}

impl Display {
    pub(super) fn new(format: OutputFormat, upload: bool) -> Option<Self> {
        (format == OutputFormat::Text
            && std::io::stderr().is_terminal()
            && Term::stderr().is_term())
        .then_some(Self {
            bar: None,
            upload,
            tick: 0,
            last_size: None,
        })
    }

    pub(super) fn draw(&mut self, frame: Frame<'_>) {
        let size = Term::stderr().size();
        let columns = usize::from(size.1);
        let message = frame.render(columns, self.upload, use_color(), self.tick);
        self.tick = self.tick.wrapping_add(1);
        let bar = self.bar.get_or_insert_with(message_bar);
        // 固定尺寸时原位覆盖整框。窗口变化或窄屏单行可能缩短，需清除旧内容。
        let same_size = self.last_size == Some(size);
        if same_size && bar.message() == message {
            return;
        }
        self.last_size = Some(size);
        if let Some(progress) = PROGRESS.get() {
            progress.set_move_cursor(same_size && columns >= FRAME_MIN_COLUMNS);
        }
        bar.set_message(message);
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}

// 按完整前缀的显示宽度截断，避免把 Emoji 的变体选择符按单个字符计宽。
fn clipped(text: &str, columns: usize) -> String {
    if columns == 0 {
        return String::new();
    }
    if width(text) <= columns {
        return text.to_owned();
    }
    let mut result = String::new();
    for ch in text.chars() {
        result.push(ch);
        if width(&result) >= columns {
            result.pop();
            break;
        }
    }
    result.push('…');
    result
}

impl Frame<'_> {
    pub(super) fn percent(&self) -> Option<u8> {
        self.total
            .filter(|&n| n > 0)
            .map(|n| (u128::from(self.position.min(n)) * 100 / u128::from(n)) as u8)
    }

    fn render(&self, columns: usize, upload: bool, color: bool, tick: usize) -> String {
        let (emoji, direction, tint) = if upload {
            ("☁️ ", "↑ 上传到云端", "35")
        } else {
            ("💻 ", "↓ 下载到本地", "36")
        };
        let paint = |s: &str| {
            if color {
                format!("\x1b[1;{tint}m{s}\x1b[0m")
            } else {
                s.to_owned()
            }
        };
        let size = columns.min(72);
        let waiting = upload && self.waiting;
        let status = if waiting { "等待确认" } else { "" };
        let processed = format_size(self.position);
        let total = self.total.filter(|&n| n > 0);
        let percent = self.percent().map(|value| format!("{value:>3}%"));
        let spin = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][tick % 10];
        if size < FRAME_MIN_COLUMNS {
            let state = if waiting {
                status
            } else {
                percent.as_deref().unwrap_or(spin)
            };
            let text = format!("{direction} {state}");
            let mark = compact_icon(emoji, &text, size);
            return clipped(&format!("{mark}{text}"), size);
        }
        let batch = match self.batch {
            Some((done, count)) if self.current_only => {
                format!(" · 当前文件 {}/{}", done + 1, count)
            }
            Some((done, count)) => format!(" · 已完成 {done}/{count}"),
            None => String::new(),
        };
        let mut title = format!("{}{direction}{batch}", icon(emoji));
        if !self.path.is_empty() {
            title.push_str(" · ");
            title.push_str(&visible(cloud139::display_path(self.path)));
        }
        let title = clipped(&title, size - 5);
        let top = format!(
            "╭─ {} {}╮",
            paint(&title),
            "─".repeat(size - 5 - width(&title))
        );
        let inner = size - 4;
        let row = |s: &str| format!("│ {s}{} │", " ".repeat(inner.saturating_sub(width(s))));
        let bar = if let (Some(n), Some(percent)) = (total, percent) {
            let length = inner - 5;
            let filled =
                (u128::from(self.position.min(n)) * length as u128 / u128::from(n)) as usize;
            format!(
                "{}{} {percent}",
                paint(&"█".repeat(filled)),
                "░".repeat(length - filled)
            )
        } else {
            format!(
                "{} {processed}  ·  {} 秒",
                paint(spin),
                self.elapsed.as_secs()
            )
        };
        let seconds = self.elapsed.as_secs_f64();
        let speed = if seconds > 0.0 {
            (self.position as f64 / seconds) as u64
        } else {
            0
        };
        let right = if waiting {
            status.to_owned()
        } else if speed == 0 {
            if seconds == 0.0 {
                "准备中"
            } else {
                "传输中"
            }
            .into()
        } else if let Some(n) = total {
            format!(
                "剩余 {} 秒",
                n.saturating_sub(self.position).div_ceil(speed)
            )
        } else {
            String::new()
        };
        // 先给剩余时间留出右侧空间，避免左侧数值位数变化时带动倒计时。
        let available = inner.saturating_sub(width(&right) + 2);
        let separator = "  ·  ";
        let amount = total.map(|n| format!("{processed} / {}", format_size(n)));
        let rate = (speed > 0).then(|| format!("{}/s", format_size(speed)));
        let left = match (amount, rate) {
            (Some(a), Some(r)) if width(&a) + width(separator) + width(&r) <= available => {
                format!("{a}{separator}{r}")
            }
            (Some(a), _) if width(&a) <= available => a,
            (_, Some(r)) if width(&r) <= available => r,
            _ => String::new(),
        };
        let gap = " ".repeat(inner.saturating_sub(width(&left) + width(&right)));
        let detail = format!("{left}{gap}{right}");
        format!(
            "{top}\n{}\n{}\n╰{}╯",
            row(&if width(&bar) > inner {
                clipped(&console::strip_ansi_codes(&bar), inner)
            } else {
                bar
            }),
            row(&clipped(&detail, inner)),
            "─".repeat(size - 2)
        )
    }
}

#[cfg(test)]
impl Display {
    pub(super) fn hidden_for_test(bar: ProgressBar, upload: bool) -> Self {
        Self {
            bar: Some(bar),
            upload,
            tick: 0,
            last_size: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaining_time_stays_at_the_right_edge_as_transfer_values_change() {
        let mut frame = Frame {
            path: "旅行.mp4",
            position: 0,
            total: Some(1000 << 20),
            elapsed: Duration::from_secs(1),
            waiting: false,
            batch: None,
            current_only: false,
        };
        for (mb, seconds, remaining) in [(1, 2, 1998), (400, 20, 30), (900, 9, 1)] {
            frame.position = mb << 20;
            frame.elapsed = Duration::from_secs(seconds);
            for upload in [true, false] {
                for columns in 28..=80 {
                    let view = frame.render(columns, upload, true, 0);
                    let detail = view.lines().nth(2).unwrap();
                    assert_eq!(width(detail), columns.min(72), "{view}");
                    assert!(
                        detail.ends_with(&format!("剩余 {remaining} 秒 │")),
                        "{view}"
                    );
                    if columns >= 48 {
                        assert!(
                            detail.contains(" / 1000 MB  ·  ") && detail.contains("/s"),
                            "{view}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn frames_fit_and_show_direction_confirmation_and_unknown_totals() {
        let mut frame = Frame {
            path: "很长的目录/计划书 {msg}.pdf",
            position: 512,
            total: Some(1024),
            elapsed: Duration::from_secs(2),
            waiting: false,
            batch: None,
            current_only: false,
        };
        for columns in [28, 48, 72, 100] {
            for upload in [true, false] {
                let view = frame.render(columns, upload, true, 0);
                assert!(view.contains(if upload {
                    "↑ 上传到云端"
                } else {
                    "↓ 下载到本地"
                }));
                assert!(view.contains("50%"));
                assert!(view.lines().all(|l| width(l) == columns.min(72)), "{view}");
            }
        }
        assert!(frame.render(72, false, false, 0).contains("剩余 2 秒"));
        for (upload, mark, direction) in [
            (true, "☁️ ", "↑ 上传到云端"),
            (false, "💻 ", "↓ 下载到本地"),
        ] {
            let text = format!("{direction}  50%");
            let columns = width(mark) + width(&text);
            assert_eq!(
                frame.render(columns, upload, false, 0),
                format!("{}{text}", icon(mark))
            );
            assert_eq!(frame.render(columns - 1, upload, false, 0), text);
        }
        frame.waiting = true;
        frame.position = 1024;
        let waiting = frame.render(48, true, false, 0);
        assert!(waiting.contains("等待确认 │") && !waiting.contains("剩余"));
        assert!(!frame.render(48, false, false, 0).contains("等待确认"));
        frame.total = None;
        let unknown = frame.render(48, false, false, 0);
        assert!(!unknown.contains("剩余"));
        assert!(unknown.contains("1 KB") && unknown.contains("2 秒") && !unknown.contains('%'));
        let mut calls = 0;
        suspend(|| calls += 1);
        assert_eq!(calls, 1);
    }
}
