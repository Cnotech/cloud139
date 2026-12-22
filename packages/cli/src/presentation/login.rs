//! 扫码登录只在终端显示二维码，不写入日志。

use anyhow::{bail, ensure};
use console::Term;
use qrcode::{EcLevel, QrCode, render::unicode::Dense1x2};
use std::io::{self, IsTerminal};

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
        // 四周各留四个模块，每行显示两排，末尾为终端光标留一行。
        let width = code.width() + 8;
        if width <= usize::from(cols) && width.div_ceil(2) < usize::from(rows) {
            return Ok(code.render::<Dense1x2>().quiet_zone(true).build());
        }
    }
    bail!("终端窗口过小，请放大窗口后重新扫码登录")
}

pub(crate) fn show_qr(terminal: &Term, url: &str) -> anyhow::Result<()> {
    let size = terminal
        .size_checked()
        .filter(|&(rows, cols)| rows > 0 && cols > 0)
        .unwrap_or((24, 80));
    let qr = render_qr(url, size)?;
    terminal.write_line("请使用中国移动云盘 App 或微信扫码，5 分钟内在手机上确认登录")?;
    for line in qr.lines() {
        anstream::eprintln!("\x1b[30;107m{line}\x1b[0m");
    }
    Ok(())
}

pub(crate) fn scanned() {
    anstream::eprintln!("已扫码，请在手机上确认登录");
}

#[cfg(test)]
mod tests {
    use super::render_qr;

    #[test]
    fn qr_keeps_quiet_zone_and_fits_small_terminals() {
        let url = "https://yun.139.com/w/#/qrcLogin?sID=TestQrNoAuth0123&dID=abcdef0123456789abcdef0123456789&cType=9";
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
