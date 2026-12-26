//! 扫码登录只在终端显示二维码，不写入日志。

use crate::cli::OutputFormat;
use crate::presentation::console::icon;
use crate::presentation::progress::display::{message_bar, use_color};
use anyhow::{bail, ensure};
use cloud139_interactive::ui::login::{Codes, LoginPanel, Mode, ScanState};
use console::Term;
use indicatif::{ProgressBar, ProgressStyle};
use ratatui::style::Color;
use std::io::{self, IsTerminal};
use std::time::Duration;

pub(crate) fn terminal() -> anyhow::Result<Term> {
    let terminal = Term::stderr();
    ensure!(
        io::stderr().is_terminal() && terminal.is_term(),
        "扫码登录需要标准错误连接终端，请在终端运行或使用 login -t"
    );
    Ok(terminal)
}

/// 仅在明显需要等待时显示，防止本地校验失败时闪烁。
pub(crate) async fn waiting<T>(
    format: OutputFormat,
    message: &'static str,
    task: impl Future<Output = T>,
) -> T {
    if format != OutputFormat::Text || !io::stderr().is_terminal() || !Term::stderr().is_term() {
        return task.await;
    }
    tokio::pin!(task);
    tokio::select! {
        result = &mut task => return result,
        _ = tokio::time::sleep(Duration::from_millis(180)) => {}
    }
    let bar = message_bar();
    spin(&bar, message);
    let result = task.await;
    bar.finish_and_clear();
    result
}

fn spin(bar: &ProgressBar, message: &str) {
    bar.set_style(ProgressStyle::with_template("{spinner} {msg}").expect("固定登录模板"));
    bar.set_message(message.to_owned());
    bar.enable_steady_tick(Duration::from_millis(100));
}

pub(crate) struct QrPrompt {
    bar: ProgressBar,
    size: (u16, u16),
    mode: Mode,
}

impl QrPrompt {
    pub(crate) fn show(terminal: &Term, url: &str, format: OutputFormat) -> anyhow::Result<Self> {
        let size = terminal
            .size_checked()
            .filter(|&(rows, cols)| rows > 0 && cols > 0)
            .unwrap_or((24, 80));
        let mode = if format == OutputFormat::Text {
            Mode::Command
        } else {
            Mode::Minimal
        };
        let codes = Codes::new(url).ok_or_else(|| anyhow::anyhow!("无法生成登录二维码"))?;
        let message = panel(
            &ScanState::Waiting(codes),
            size,
            mode,
            use_color(),
            has_visible_console_window(),
        )?;
        let bar = message_bar();
        bar.set_message(message);
        crate::debug!("已显示登录二维码 event=qr_prompt state=shown");
        Ok(Self { bar, size, mode })
    }

    fn update(&self, state: ScanState) {
        let message = panel(&state, self.size, self.mode, use_color(), false)
            .unwrap_or_else(|_| state.message().to_owned());
        self.bar.set_message(message);
    }

    pub(crate) fn scanned(&self) {
        self.update(ScanState::Scanned);
        crate::debug!("已收起二维码，等待手机确认 event=qr_prompt state=scanned");
    }

    pub(crate) fn confirmed(&self) {
        self.update(ScanState::Verifying);
        crate::debug!("已收起二维码，开始验证登录信息 event=qr_prompt state=confirmed");
    }

    pub(crate) fn clear(&self) {
        if !self.bar.is_finished() {
            self.bar.finish_and_clear();
            crate::debug!("已清除扫码提示 event=qr_prompt state=cleared");
        }
    }
}

impl Drop for QrPrompt {
    fn drop(&mut self) {
        self.clear();
    }
}

fn paint(s: &str, style: &str, color: bool) -> String {
    if color {
        format!("\x1b[{style}m{s}\x1b[0m")
    } else {
        s.to_owned()
    }
}

fn has_visible_console_window() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::GetConsoleWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;

        // ConPTY 也可能返回窗口句柄，但实际显示由外部终端负责。
        // SAFETY: 只查询当前进程的控制台窗口，不持有或关闭句柄。
        unsafe {
            let window = GetConsoleWindow();
            !window.is_null() && IsWindowVisible(window) != 0
        }
    }
    #[cfg(not(windows))]
    false
}

// 新宋体缺少上半块，且下半块会覆盖右侧空格。每格都绘制下半块，
// 用背景表示上半格、前景表示下半格，纯色格的前景和背景相同。
fn conhost_qr_line(line: &str) -> String {
    let mut output = String::new();
    let mut previous = None;
    for cell in line.chars() {
        if previous != Some(cell) {
            output.push_str(match cell {
                ' ' => "\x1b[97;107m",
                '█' => "\x1b[30;40m",
                '▀' => "\x1b[97;40m",
                '▄' => "\x1b[30;107m",
                _ => unreachable!("Dense1x2 只生成四种单元格"),
            });
            previous = Some(cell);
        }
        output.push('▄');
    }
    output.push_str("\x1b[0m");
    output
}

fn panel(
    state: &ScanState,
    (rows, cols): (u16, u16),
    mode: Mode,
    color: bool,
    conhost: bool,
) -> anyhow::Result<String> {
    let title = format!("{}扫码登录", icon("📱 "));
    let Some(panel) = LoginPanel::new(state, cols, rows, mode, &title) else {
        bail!("终端窗口过小，请放大窗口后重新扫码登录");
    };
    let mut output = String::new();
    for (i, line) in panel.lines().iter().enumerate() {
        if i > 0 {
            output.push('\n');
        }
        for span in &line.spans {
            let value = &span.content;
            if !color {
                output.push_str(value);
                continue;
            }
            match span.style.fg {
                Some(Color::Black) if conhost => output.push_str(&conhost_qr_line(value)),
                Some(Color::Black) => output.push_str(&paint(value, "30;107", color)),
                Some(Color::DarkGray) => output.push_str(&paint(value, "90", color)),
                Some(Color::Cyan) => output.push_str(&paint(value, "1;36", color)),
                _ => output.push_str(value),
            }
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use console::measure_text_width as width;
    use console::strip_ansi_codes;

    const SAMPLE: &str = "https://yun.139.com/w/#/qrcLogin?sID=TestQrNoAuth0123&dID=abcdef0123456789abcdef0123456789&cType=9";

    #[test]
    fn login_panel_fits_without_clipping_the_code_or_its_quiet_zone() {
        let state = ScanState::Waiting(Codes::new(SAMPLE).unwrap());
        for size in [(32, 90), (29, 53), (26, 80), (24, 80), (24, 48), (24, 45)] {
            for color in [true, false] {
                let view = panel(&state, size, Mode::Command, color, false).unwrap();
                assert_eq!(view.contains('\x1b'), color);
                let plain = strip_ansi_codes(&view);
                let lines: Vec<_> = plain.lines().collect();
                assert!(lines.len() <= usize::from(size.0));
                assert!(lines.iter().all(|line| width(line) <= usize::from(size.1)));
                assert!(!plain.contains("sID="));
                assert!(plain.contains("微信"));
                assert!(!plain.contains("5 分钟") && !plain.contains("请勿分享二维码"));
                let framed = plain.starts_with('╭');
                assert_eq!(framed, size.0 >= 29);
                assert_eq!(plain.contains("扫描左侧二维码"), !framed && size.1 == 80);
                if framed {
                    assert!(lines.iter().all(|line| width(line) == width(lines[0])));
                }
                if size.1 >= 49 {
                    assert!(plain.contains("等待扫码"));
                }
            }
        }
        for size in [(22, 80), (32, 44)] {
            assert!(panel(&state, size, Mode::Command, false, false).is_err());
        }
    }

    #[test]
    fn conhost_qr_paints_both_halves_even_next_to_solid_cells() {
        let line = conhost_qr_line("  ▀▀██▄▄  ");
        assert_eq!(
            line,
            "\x1b[97;107m▄▄\x1b[97;40m▄▄\x1b[30;40m▄▄\x1b[30;107m▄▄\x1b[97;107m▄▄\x1b[0m"
        );
        assert_eq!(width(&line), 10);
    }

    #[test]
    fn only_color_conhost_uses_lower_blocks_for_the_entire_qr() {
        for size in [(30, 120), (24, 80), (24, 45)] {
            let state = ScanState::Waiting(Codes::new(SAMPLE).unwrap());
            for mode in [Mode::Command, Mode::Minimal] {
                let ordinary = panel(&state, size, mode, true, false).unwrap();
                let conhost = panel(&state, size, mode, true, true).unwrap();
                assert!(ordinary.lines().map(width).eq(conhost.lines().map(width)));
                assert!(ordinary.contains('▀'));
                assert!(!conhost.contains(['█', '▀']));
                let expected = if size.0 >= 25 { 49 * 25 } else { 45 * 23 };
                assert_eq!(conhost.matches('▄').count(), expected);
                assert_eq!(
                    panel(&state, size, mode, false, true).unwrap(),
                    panel(&state, size, mode, false, false).unwrap()
                );
            }
        }
    }

    #[test]
    fn structured_login_keeps_only_the_scan_instructions_and_code() {
        let size = (32, 90);
        let state = ScanState::Waiting(Codes::new(SAMPLE).unwrap());
        let plain = panel(&state, size, Mode::Minimal, false, false).unwrap();
        assert!(plain.contains('█') && plain.contains("微信"));
        assert!(!plain.contains(['╭', '📱', '\x1b']));
        for status in [ScanState::Scanned, ScanState::Verifying] {
            assert_eq!(
                panel(&status, size, Mode::Minimal, false, false).unwrap(),
                status.message()
            );
        }
    }
}
