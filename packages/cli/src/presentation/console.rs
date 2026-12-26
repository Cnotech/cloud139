use crate::cli::OutputFormat;
use serde::Serialize;
use std::io::{self, IsTerminal, Write};

#[derive(Clone, Copy)]
pub(crate) struct Console {
    pub(crate) format: OutputFormat,
    command: &'static str,
}

impl Console {
    pub(crate) fn new(format: OutputFormat, command: &'static str) -> Self {
        Self { format, command }
    }

    pub(crate) fn event(&self, event: &'static str, data: impl Serialize) -> anyhow::Result<()> {
        if self.format == OutputFormat::Ndjson {
            #[derive(Serialize)]
            struct Record<T> {
                schema_version: u8,
                command: &'static str,
                event: &'static str,
                #[serde(flatten)]
                data: T,
            }
            write_line(&Record {
                schema_version: 1,
                command: self.command,
                event,
                data,
            })?;
        }
        Ok(())
    }

    pub(crate) fn result(&self, data: impl Serialize) -> anyhow::Result<()> {
        match self.format {
            OutputFormat::Text => Ok(()),
            OutputFormat::Json => write_line(&data),
            OutputFormat::Ndjson => {
                #[derive(Serialize)]
                struct ResultData<T> {
                    result: T,
                }
                self.event("result", ResultData { result: data })
            }
        }
    }
}

fn write_line(value: &impl Serialize) -> anyhow::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    let mut stdout = io::stdout().lock();
    ignore_closed_pipe(stdout.write_all(&line).and_then(|_| stdout.flush()))?;
    Ok(())
}

fn ignore_closed_pipe(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}

pub(super) fn stdout_text(
    write: impl FnOnce(&mut dyn Write, Option<usize>) -> io::Result<()>,
) -> io::Result<()> {
    ignore_closed_pipe(try_stdout_text(write))
}

/// 服务就绪信息必须成功送达，管道关闭时也要让调用方收到错误。
pub(super) fn try_stdout_text(
    write: impl FnOnce(&mut dyn Write, Option<usize>) -> io::Result<()>,
) -> io::Result<()> {
    let stdout = io::stdout();
    let columns = stdout
        .is_terminal()
        .then(|| usize::from(console::Term::stdout().size().1));
    let mut writer = anstream::AutoStream::auto(stdout.lock());
    write(&mut writer, columns)?;
    writer.flush()
}

// 按完整前缀的显示宽度截断，避免把 Emoji 的变体选择符按单个字符计宽。
pub(super) fn clipped(text: &str, columns: usize) -> String {
    use console::measure_text_width as width;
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

pub(crate) fn visible(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(char::is_control) {
        return text.into();
    }
    let mut out = String::new();
    for c in text.chars() {
        if c.is_control() {
            out.extend(c.escape_default())
        } else {
            out.push(c)
        }
    }
    out.into()
}

pub(crate) fn icon(value: &'static str) -> &'static str {
    if std::env::var_os("NO_EMOJI").is_some_and(|v| !v.is_empty()) {
        ""
    } else {
        value
    }
}

/// 紧凑布局先保留完整正文，剩余列宽足够时再显示图标。
pub(super) fn compact_icon(value: &'static str, text: &str, columns: usize) -> &'static str {
    use console::measure_text_width as width;
    if width(value) + width(text) <= columns {
        icon(value)
    } else {
        ""
    }
}

pub(crate) fn format_size(size: u64) -> String {
    let mut value = size as f64;
    for unit in ["B", "KB", "MB", "GB", "TB", "PB", "EB"] {
        if value < 1024.0 {
            return format!("{} {unit}", format!("{value:.1}").trim_end_matches(".0"));
        }
        value /= 1024.0;
    }
    unreachable!("u64 字节数不超过 16 EB")
}
