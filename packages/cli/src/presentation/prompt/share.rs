use crate::error::CommandExit;
use std::io::{self, BufRead, IsTerminal, Read};

pub(crate) fn can_prompt() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}
pub(crate) async fn line() -> anyhow::Result<String> {
    // 未关闭的管道可能无限等待。中断时不让运行时等待阻塞读取线程。
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("share-stdin".into())
        .spawn(move || {
            let _ = tx.send(read_line());
        })?;
    rx.await?
}
fn read_line() -> anyhow::Result<String> {
    let mut s = String::new();
    io::stdin()
        .lock()
        .take(32)
        .read_line(&mut s)
        .map_err(|_| CommandExit::new(2, "无法读取提取码"))?;
    if s.ends_with('\n') {
        s.pop();
        if s.ends_with('\r') {
            s.pop();
        }
    }
    Ok(s)
}
pub(crate) fn ask(retry: bool) -> anyhow::Result<String> {
    let term = console::Term::stderr();
    #[cfg(unix)]
    let _raw = super::delete::Keyboard::enable()?;
    term.write_str(if retry {
        "提取码错误，请重新输入（不回显）："
    } else {
        "请输入提取码（不回显）："
    })?;
    let result = read(&term);
    term.write_line("")?;
    result
}
#[cfg(unix)]
fn read(_: &console::Term) -> anyhow::Result<String> {
    let mut line = Vec::new();
    for byte in io::stdin().lock().bytes() {
        match byte? {
            b'\r' | b'\n' => break,
            3 => return Err(CommandExit::new(130, "操作已中断").into()),
            4 => {
                line.clear();
                break;
            }
            8 | 127 => while line.pop().is_some_and(|b| b & 0xc0 == 0x80) {},
            b if line.len() < 32 => line.push(b),
            _ => {}
        }
    }
    Ok(String::from_utf8(line).unwrap_or_default())
}
#[cfg(not(unix))]
fn read(term: &console::Term) -> anyhow::Result<String> {
    use console::Key;
    let mut line = String::new();
    loop {
        match term.read_key_raw()? {
            Key::Enter => return Ok(line),
            Key::CtrlC => return Err(CommandExit::new(130, "操作已中断").into()),
            Key::Backspace => {
                line.pop();
            }
            Key::Char(c) if line.len() < 32 => line.push(c),
            _ => {}
        }
    }
}
