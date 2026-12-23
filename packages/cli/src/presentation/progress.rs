//! 终端只刷新一个传输框。并发任务共用统计，日志输出时暂停重绘。
use super::console::{format_size, icon, visible};
use crate::cli::OutputFormat;
use console::{Term, measure_text_width as width};
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use std::io::IsTerminal;
use std::sync::OnceLock;
use std::time::Duration;

static PROGRESS: OnceLock<MultiProgress> = OnceLock::new();

pub(crate) fn suspend(output: impl FnOnce()) {
    match PROGRESS.get() {
        Some(progress) => progress.suspend(output),
        None => output(),
    }
}

/// 临时状态共用同一绘制目标，日志写入时由 suspend 协调重绘。
pub(super) fn message_bar() -> ProgressBar {
    let bar = ProgressBar::new_spinner()
        .with_style(ProgressStyle::with_template("{msg}").expect("固定进度模板"));
    PROGRESS.get_or_init(MultiProgress::new).add(bar)
}

pub(super) fn use_color() -> bool {
    console::colors_enabled_stderr() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
}

pub(super) struct Display {
    bar: Option<ProgressBar>,
    upload: bool,
    tick: usize,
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
        })
    }

    pub(super) fn draw(&mut self, frame: Frame<'_>) {
        let columns = usize::from(Term::stderr().size().1);
        let message = frame.render(columns, self.upload, use_color(), self.tick);
        self.tick = self.tick.wrapping_add(1);
        let bar = self.bar.get_or_insert_with(message_bar);
        bar.set_message(message);
    }

    pub(super) fn clear(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        self.clear();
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
        let percent = total.map(|n| {
            format!(
                "{:>3}%",
                u128::from(self.position.min(n)) * 100 / u128::from(n)
            )
        });
        let spin = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][tick % 10];
        if size < 28 {
            let state = if waiting {
                status
            } else {
                percent.as_deref().unwrap_or(spin)
            };
            return clipped(&format!("{direction} {state}"), size);
        }
        let batch = match self.batch {
            Some((done, count)) if self.current_only => {
                format!(" · 当前文件 {}/{}", done + 1, count)
            }
            Some((done, count)) => format!(" · 已完成 {done}/{count}"),
            None => String::new(),
        };
        let title = format!("{}{direction}{batch} · {}", icon(emoji), visible(self.path));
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
        let amount = total.map(|n| format!("{processed} / {}", format_size(n)));
        let rate = format!("{}/s", format_size(speed));
        let eta = total.filter(|_| speed > 0).map(|n| {
            format!(
                "剩余 {} 秒",
                n.saturating_sub(self.position).div_ceil(speed)
            )
        });
        let mut parts = Vec::new();
        if let Some(amount) = amount {
            parts.push(amount);
        }
        if waiting {
            parts.push(status.to_owned());
        } else if speed == 0 {
            parts.push(
                if seconds == 0.0 {
                    "准备中"
                } else {
                    "传输中"
                }
                .into(),
            );
        }
        if speed > 0 {
            parts.push(rate);
        }
        if !waiting && let Some(eta) = eta {
            parts.push(eta);
        }
        while parts.len() > 1 && width(&parts.join("  ·  ")) > inner {
            parts.pop();
        }
        let detail = parts.join("  ·  ");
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
mod tests {
    use super::*;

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
        frame.waiting = true;
        frame.position = 1024;
        assert!(frame.render(48, true, false, 0).contains("等待确认"));
        assert!(!frame.render(48, false, false, 0).contains("等待确认"));
        frame.total = None;
        let unknown = frame.render(48, false, false, 0);
        assert!(unknown.contains("1 KiB") && unknown.contains("2 秒") && !unknown.contains('%'));
        let mut calls = 0;
        suspend(|| calls += 1);
        assert_eq!(calls, 1);
    }
}
