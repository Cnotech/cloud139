//! 扫码登录只在终端显示二维码，不写入日志。

use crate::cli::OutputFormat;
use crate::presentation::console::icon;
use crate::presentation::progress::display::{message_bar, use_color};
use anyhow::{bail, ensure};
use console::{Term, measure_text_width as width};
use indicatif::{ProgressBar, ProgressStyle};
use qrcode::{EcLevel, QrCode, render::unicode::Dense1x2};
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

fn render_qr(url: &str, (rows, cols): (u16, u16)) -> anyhow::Result<String> {
    for level in [EcLevel::M, EcLevel::L] {
        let code = QrCode::with_error_correction_level(url, level)?;
        // 四周各留四个模块，每行显示两排，为操作提示留一行。
        let width = code.width() + 8;
        if width <= usize::from(cols) && width.div_ceil(2) < usize::from(rows) {
            return Ok(code.render::<Dense1x2>().quiet_zone(true).build());
        }
    }
    bail!("终端窗口过小，请放大窗口后重新扫码登录")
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
    format: OutputFormat,
}

impl QrPrompt {
    pub(crate) fn show(terminal: &Term, url: &str, format: OutputFormat) -> anyhow::Result<Self> {
        let size = terminal
            .size_checked()
            .filter(|&(rows, cols)| rows > 0 && cols > 0)
            .unwrap_or((24, 80));
        let qr = render_qr(url, size)?;
        let message = panel(
            &qr,
            size,
            format == OutputFormat::Text,
            use_color(),
            has_visible_console_window(),
        );
        let bar = message_bar();
        bar.set_message(message);
        crate::debug!("已显示登录二维码 event=qr_prompt state=shown");
        Ok(Self { bar, format })
    }

    pub(crate) fn scanned(&self) {
        let message = "已扫码，请在手机上确认登录";
        if self.format == OutputFormat::Text {
            spin(&self.bar, message);
        } else {
            self.bar.set_message(message);
        }
        crate::debug!("已收起二维码，等待手机确认 event=qr_prompt state=scanned");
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

fn panel(qr: &str, (rows, cols): (u16, u16), text: bool, color: bool, conhost: bool) -> String {
    let cols = usize::from(cols);
    let code_width = width(qr.lines().next().unwrap_or_default());
    let code: Vec<_> = if color && conhost {
        qr.lines().map(conhost_qr_line).collect()
    } else {
        qr.lines()
            .map(|line| paint(line, "30;107", color))
            .collect()
    };
    let title = format!("{}扫码登录", icon("📱 "));
    let border = |line: &str| paint(line, "90", color);
    let top = |w: usize| {
        format!(
            "{} {} {}",
            border("╭─"),
            paint(&title, "1;36", color),
            border(&format!("{}╮", "─".repeat(w - width(&title) - 5)))
        )
    };
    let bottom = |w: usize| border(&format!("╰{}╯", "─".repeat(w - 2)));
    let row = |w: usize, value: &str| {
        let padding = w - 2 - width(value);
        format!(
            "{}{}{value}{}{}",
            border("│"),
            " ".repeat(padding / 2),
            " ".repeat(padding - padding / 2),
            border("│")
        )
    };
    // 窗口足够高时整体加框。边框永远在二维码的四模块静区之外。
    if text && usize::from(rows) >= code.len() + 4 && cols >= code_width + 4 && cols >= 49 {
        let w = cols.min(72).max(code_width + 4);
        let mut lines = vec![top(w)];
        lines.extend(code.iter().map(|line| row(w, line)));
        lines.push(row(w, "使用中国移动云盘 App 或微信扫码"));
        lines.push(row(
            w,
            &paint("5 分钟内在手机上确认 · 请勿分享二维码", "90", color),
        ));
        lines.push(bottom(w));
        return lines.join("\n");
    }
    // 80×24 等矮窗口将说明放到右侧，避免二维码顶部滚出窗口。
    if text && cols >= code_width + 30 && code.len() >= 8 {
        let w = (cols - code_width - 2).min(32);
        let instructions = [
            top(w),
            row(w, "中国移动云盘 App 或微信"),
            row(w, "扫描左侧二维码"),
            row(w, "在手机上确认登录"),
            border(&format!("├{}┤", "─".repeat(w - 2))),
            row(w, &paint("有效期 5 分钟", "36", color)),
            row(w, "请勿分享二维码"),
            bottom(w),
        ];
        let start = (code.len() - instructions.len()) / 2;
        let mut lines = code;
        for (line, detail) in lines[start..].iter_mut().zip(instructions) {
            line.push_str("  ");
            line.push_str(&detail);
        }
        return lines.join("\n");
    }
    let prefix = if text { icon("📱 ") } else { "" };
    let mut lines = vec![format!("{prefix}移动云盘 App 或微信扫码 · 5 分钟内确认")];
    lines.extend(code);
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::{conhost_qr_line, panel, render_qr, width};
    use console::strip_ansi_codes;

    const SAMPLE: &str = "https://yun.139.com/w/#/qrcLogin?sID=TestQrNoAuth0123&dID=abcdef0123456789abcdef0123456789&cType=9";

    #[test]
    fn login_panel_fits_without_clipping_the_code_or_its_quiet_zone() {
        for size in [(32, 90), (29, 53), (26, 80), (24, 80), (24, 48), (24, 45)] {
            let qr = render_qr(SAMPLE, size).unwrap();
            for color in [true, false] {
                let view = panel(&qr, size, true, color, false);
                assert_eq!(view.contains('\x1b'), color);
                let plain = strip_ansi_codes(&view);
                let lines: Vec<_> = plain.lines().collect();
                assert!(lines.len() <= usize::from(size.0));
                assert!(lines.iter().all(|line| width(line) <= usize::from(size.1)));
                assert!(!plain.contains("sID="));
                assert!(plain.contains("微信") && plain.contains("5 分钟"));
                let framed = plain.starts_with('╭');
                assert_eq!(framed, size.0 >= 29);
                assert_eq!(plain.contains("扫描左侧二维码"), !framed && size.1 == 80);
                if framed {
                    assert!(lines.iter().all(|line| width(line) == width(lines[0])));
                }
                let offset = usize::from(framed || size.1 < 75);
                for (i, row) in qr.lines().enumerate() {
                    assert!(lines[offset + i].contains(row));
                }
            }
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
            let qr = render_qr(SAMPLE, size).unwrap();
            for text in [true, false] {
                let ordinary = panel(&qr, size, text, true, false);
                let conhost = panel(&qr, size, text, true, true);
                assert!(ordinary.lines().map(width).eq(conhost.lines().map(width)));
                assert!(ordinary.contains('▀'));
                assert!(!conhost.contains(['█', '▀']));
                assert_eq!(
                    conhost.matches('▄').count(),
                    qr.lines().map(width).sum::<usize>()
                );
                assert_eq!(
                    panel(&qr, size, text, false, true),
                    panel(&qr, size, text, false, false)
                );
            }
        }
    }

    #[test]
    fn structured_login_keeps_only_the_scan_instructions_and_code() {
        let size = (32, 90);
        let qr = render_qr(SAMPLE, size).unwrap();
        let plain = panel(&qr, size, false, false, false);
        assert!(plain.ends_with(&qr));
        assert!(!plain.contains(['╭', '📱', '\x1b']));
    }

    #[test]
    fn qr_keeps_quiet_zone_and_fits_small_terminals() {
        let url = SAMPLE;
        for (size, width, height) in [((32, 90), 49, 25), ((24, 80), 45, 23)] {
            let qr = render_qr(url, size).unwrap();
            assert_eq!(qr.lines().count(), height);
            assert!(qr.lines().all(|l| l.chars().count() == width
                && l.starts_with("    ")
                && l.ends_with("    ")));
            assert!(qr.lines().take(2).all(|l| l.trim().is_empty()));
            assert!(qr.contains('█'));
        }
        assert!(render_qr(url, (22, 80)).is_err());
        assert!(render_qr(url, (32, 44)).is_err());
    }
}
