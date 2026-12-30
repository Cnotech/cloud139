//! 回收确认仅占用标准错误，终端按键不回显。
use crate::cli::OutputFormat;
use crate::error::CommandExit;
use crate::presentation::console::{icon, visible};
use crate::presentation::progress::display::{message_bar, use_color};
use console::{Term, measure_text_width as width};
use std::io::{self, IsTerminal};

#[cfg(unix)]
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcsetattr};

/// 绘制前就启用单键输入，避免快速按键被终端按行缓存。
#[cfg(unix)]
pub(super) struct Keyboard(Termios);

#[cfg(unix)]
impl Keyboard {
    pub(super) fn enable() -> io::Result<Self> {
        let saved = tcgetattr(io::stdin())?;
        let mut raw = saved.clone();
        raw.make_raw();
        raw.output_modes = saved.output_modes;
        tcsetattr(io::stdin(), OptionalActions::Flush, &raw)?;
        Ok(Self(saved))
    }
}

#[cfg(unix)]
impl Drop for Keyboard {
    fn drop(&mut self) {
        let _ = tcsetattr(io::stdin(), OptionalActions::Now, &self.0);
    }
}

pub(crate) async fn confirm(
    path: &str,
    directory: bool,
    format: OutputFormat,
) -> anyhow::Result<bool> {
    let path = visible(path);
    let term = Term::stderr();
    let keyboard = io::stdin().is_terminal();
    #[cfg(unix)]
    let _keyboard = keyboard.then(Keyboard::enable).transpose()?;

    let (rows, cols) = term.size();
    let terminal = format == OutputFormat::Text && io::stderr().is_terminal();
    let bar = if keyboard
        && terminal
        && term.is_term()
        && std::env::var("TERM").as_deref() != Ok("dumb")
        && let Some(frame) = panel(&path, directory, rows.into(), cols.into(), use_color())
    {
        let bar = message_bar();
        bar.set_message(frame);
        Some(bar)
    } else {
        term.write_str(&prompt(&path, directory, terminal))?;
        None
    };

    let answer = tokio::task::spawn_blocking(move || {
        if keyboard {
            return read_key();
        }
        // 管道按整行判断，避免将以 y 开头的其他内容当成同意。
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        let answer = line.trim();
        Ok(answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes"))
    })
    .await;
    if let Some(bar) = bar {
        bar.finish_and_clear();
    } else {
        term.write_line("")?;
    }
    answer?
}

fn prompt(path: &str, directory: bool, terminal: bool) -> String {
    let mark = if terminal { icon("🗑️ ") } else { "" };
    let contents = if directory { " 及其全部内容" } else { "" };
    format!("{mark}确认将 {path}{contents} 移入回收站？ [y/N] ")
}

#[cfg(unix)]
fn read_key() -> anyhow::Result<bool> {
    use std::io::Read;
    let mut key = [0; 1];
    if io::stdin().read(&mut key)? == 0 {
        return Ok(false);
    }
    match key[0] {
        b'y' | b'Y' => Ok(true),
        b'\x03' => Err(CommandExit::new(130, "操作已中断").into()),
        _ => Ok(false),
    }
}

#[cfg(not(unix))]
fn read_key() -> anyhow::Result<bool> {
    let term = Term::stderr();
    read_console_answer(|| term.read_key_raw())
}

#[cfg(any(not(unix), test))]
fn read_console_answer(mut next: impl FnMut() -> io::Result<console::Key>) -> anyhow::Result<bool> {
    use console::Key;
    loop {
        match next()? {
            // Windows 控制台可能在大写字母之前单独送达 Shift 按下事件。
            Key::Shift => continue,
            Key::Char('y' | 'Y') => return Ok(true),
            Key::CtrlC => return Err(CommandExit::new(130, "操作已中断").into()),
            _ => return Ok(false),
        }
    }
}

fn panel(path: &str, directory: bool, rows: usize, columns: usize, color: bool) -> Option<String> {
    let frame = columns.min(72);
    if frame < 28 {
        return None;
    }
    let inner = frame - 4;
    let paint = |text: &str, style: &str| {
        if color {
            format!("\x1b[{style}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    };
    let border = |text: &str| paint(text, "90");
    let row = |value: &str| {
        let pad = " ".repeat(inner.saturating_sub(width(value)));
        format!("{} {value}{pad} {}", border("│"), border("│"))
    };
    let title = format!("{}移入回收站？", icon("🗑️  "));
    let rule = "─".repeat(frame - width(&title) - 5);
    let mut lines = vec![format!(
        "{} {} {}",
        border("╭─"),
        paint(&title, "1;33"),
        border(&format!("{rule}╮"))
    )];
    // 回收前保留完整路径，长路径换行，避免截断同名前缀下的文件。
    let mark = icon(if directory { "📁 " } else { "📄 " });
    let mut line = mark.to_owned();
    for ch in path.chars() {
        line.push(ch);
        if width(&line) > inner {
            line.pop();
            lines.push(row(&paint(&line, "1")));
            line = " ".repeat(width(mark));
            line.push(ch);
        }
    }
    let mut target = paint(&line, "1");
    if directory {
        let hint = "包含全部子目录和文件";
        let suffix = format!(" · {hint}");
        if width(&line) + width(&suffix) <= inner {
            target.push_str(&paint(&suffix, "90"));
        } else {
            lines.push(row(&target));
            target = " ".repeat(width(mark)) + &paint(hint, "90");
        }
    }
    lines.push(row(&target));
    lines.push(row(&format!(
        "{}  y 确认 · 回车取消",
        paint("[y/N]", "1;36")
    )));
    lines.push(border(&format!("╰{}╯", "─".repeat(frame - 2))));
    // 高度不够时改用普通提示，防止终端丢掉路径或按键说明。
    (lines.len() < rows).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use console::Key;

    #[test]
    fn console_confirmation_skips_shift_until_the_first_answer() {
        for (keys, expected) in [
            (vec![Key::Char('y')], true),
            (vec![Key::Char('Y')], true),
            (vec![Key::Shift, Key::Char('Y')], true),
            (vec![Key::Shift, Key::Shift, Key::Char('N')], false),
            (vec![Key::Shift, Key::Enter], false),
            (vec![Key::Char('x'), Key::Char('y')], false),
            (vec![Key::Unknown, Key::Char('Y')], false),
        ] {
            let mut keys = keys.into_iter();
            assert_eq!(
                read_console_answer(|| Ok(keys.next().unwrap())).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn console_confirmation_preserves_interrupt_after_shift() {
        let mut keys = [Key::Shift, Key::CtrlC].into_iter();
        let error = read_console_answer(|| Ok(keys.next().unwrap())).unwrap_err();
        assert_eq!(error.downcast_ref::<CommandExit>().unwrap().code(), 130);
    }

    #[test]
    fn single_line_prompt_only_decorates_terminal_text() {
        for (directory, expected) in [
            (false, "确认将 /资料 移入回收站？ [y/N] "),
            (true, "确认将 /资料 及其全部内容 移入回收站？ [y/N] "),
        ] {
            assert_eq!(prompt("/资料", directory, false), expected);
            assert_eq!(
                prompt("/资料", directory, true),
                format!("{}{expected}", icon("🗑️ "))
            );
        }
    }

    #[test]
    fn directory_hint_follows_the_path_in_secondary_color() {
        let frame = panel("/资料", true, 24, 48, true).unwrap();
        assert_eq!(frame.lines().count(), 4);
        assert!(frame.contains("/资料\x1b[0m\x1b[90m · 包含全部子目录和文件\x1b[0m"));
        let narrow = panel("/资料", true, 24, 28, false).unwrap();
        assert!(narrow.lines().nth(1).unwrap().contains("/资料"));
        assert!(
            narrow
                .lines()
                .nth(2)
                .unwrap()
                .contains("包含全部子目录和文件")
        );
    }

    #[test]
    fn removal_panel_fits_and_preserves_the_full_target() {
        let path = format!("/{}终稿.txt", "备份/".repeat(15));
        for cols in [28, 40, 72, 120] {
            for directory in [false, true] {
                for color in [false, true] {
                    let frame = panel(&path, directory, 24, cols, color).unwrap();
                    for line in frame.lines() {
                        assert_eq!(width(line), cols.min(72), "{line:?}");
                    }
                    assert_eq!(frame.matches("备").count(), 15);
                    assert!(frame.contains("[y/N]"));
                    assert_eq!(frame.contains("包含全部子目录和文件"), directory);
                    assert_eq!(frame.contains('\x1b'), color);
                }
            }
        }
        assert!(panel(&path, false, 4, 40, false).is_none());
        assert!(panel(&path, true, 24, 20, false).is_none());
    }
}
