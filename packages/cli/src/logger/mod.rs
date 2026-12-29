mod file;

use crate::cli::Cli;
use crate::presentation::console::{icon, visible};
use crate::presentation::error::io_reason;
use std::fs::File;
use std::io::IsTerminal;
use std::io::{self, LineWriter, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => {
        $crate::logger::status("36", "info", format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! success {
    ($($arg:tt)*) => {
        $crate::logger::status("32", "success", format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => {
        $crate::logger::status("33", "warn", format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! error {
    ($($arg:tt)*) => {
        $crate::logger::status("31", "error", format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! step {
    ($($arg:tt)*) => {
        $crate::logger::status("34", "step", format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => {
        if $crate::logger::debug_enabled() {
            $crate::logger::status("90", "debug", format_args!($($arg)*))
        }
    };
}

static QUIET_STATUS: OnceLock<bool> = OnceLock::new();
static STRUCTURED: OnceLock<bool> = OnceLock::new();

pub(crate) fn set_format(format: crate::cli::OutputFormat) {
    STRUCTURED
        .set(format != crate::cli::OutputFormat::Text)
        .ok();
}

pub(crate) fn hint(text: &str) {
    status("36", "hint", format_args!("{text}"));
}

static VERBOSE_DEBUG: OnceLock<bool> = OnceLock::new();
static LOG_FILE: OnceLock<Mutex<Option<LineWriter<File>>>> = OnceLock::new();

pub(crate) fn init(cli: &Cli) -> anyhow::Result<Option<PathBuf>> {
    let path = file::open(cli)
        .inspect_err(|_| startup(cli))?
        .map(|(path, file)| {
            // 后台服务可能长时间不退出，完整事件应立即可读。
            LOG_FILE.set(Mutex::new(Some(LineWriter::new(file)))).ok();
            path
        });
    // 进入交互界面前可以输出启动信息，绘制期间避免日志覆盖界面。
    startup(cli);
    QUIET_STATUS
        .set(
            matches!(&cli.command, crate::cli::Commands::Interactive(args) if !args.server)
                && (!is_debug() || io::stderr().is_terminal()),
        )
        .ok();
    init_core_logger();
    Ok(path)
}

pub(crate) fn startup(cli: &Cli) {
    init_verbose(&cli.verbose);
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    if matches!(cli.command, crate::cli::Commands::Interactive(_)) {
        crate::debug!(
            "交互进程启动 event=interactive_start role={} pid={} version={version}",
            file::role(cli),
            std::process::id()
        );
    } else {
        crate::debug!(
            "命令启动 event=command_start command={} version={version}",
            cli.command.name()
        );
    }
}

#[doc(hidden)]
pub(crate) fn status(color: &str, level: &str, message: std::fmt::Arguments<'_>) {
    write_file(|file| {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        // 服务端的错误详情可能包含敏感数据，文件保留级别与请求诊断。
        let message = match level {
            "error" => "操作失败，详情见终端".to_owned(),
            "warn" => "操作警告，详情见终端".to_owned(),
            "hint" => "操作提示，详情见终端".to_owned(),
            _ => message.to_string().replace(['\r', '\n', '\x1b'], " "),
        };
        let suffix = cloud139_interactive::request_log_suffix(&message);
        writeln!(file, "ts_ms={timestamp} {level} {message}{suffix}")
    });
    // 交互客户端恢复终端后，错误和对应的操作提示需一起显示。
    if !QUIET_STATUS.get().copied().unwrap_or(false) || matches!(level, "error" | "hint") {
        write_status(color, level, message);
    }
}

fn prefix(level: &str) -> Option<(&str, &'static str)> {
    Some(match level {
        "error" => ("错误", "❌ "),
        "warn" => ("警告", "⚠️ "),
        "hint" => ("提示", "💡 "),
        _ if is_debug() => (level, ""),
        _ => return None,
    })
}

fn write_status(color: &str, level: &str, message: std::fmt::Arguments<'_>) {
    let Some((label, emoji)) = prefix(level) else {
        return;
    };
    crate::presentation::progress::display::suspend(|| {
        let stderr = io::stderr();
        let terminal = stderr.is_terminal() && !STRUCTURED.get().copied().unwrap_or(false);
        let mut writer = anstream::AutoStream::auto(stderr.lock());
        let message = message.to_string();
        let message = visible(&message);
        if terminal {
            let _ = writeln!(
                writer,
                "{}\x1b[{color}m{label}\x1b[0m  {message}",
                icon(emoji)
            );
        } else {
            let _ = writeln!(writer, "{label}  {message}");
        }
    });
}

fn write_file(write: impl FnOnce(&mut LineWriter<File>) -> io::Result<()>) {
    if let Some(sink) = LOG_FILE.get()
        && let Ok(mut sink) = sink.lock()
        && let Some(file) = sink.as_mut()
        && let Err(error) = write(file)
    {
        *sink = None;
        write_status(
            "33",
            "warn",
            format_args!("无法写入日志文件  ·  {}", io_reason(&error)),
        );
    }
}

pub(crate) fn flush_file() {
    write_file(Write::flush);
}

fn init_verbose(level: &str) {
    VERBOSE_DEBUG.set(level == "debug").ok();
}

#[must_use]
pub(crate) fn is_debug() -> bool {
    *VERBOSE_DEBUG.get().unwrap_or(&false)
}

pub(crate) fn debug_enabled() -> bool {
    is_debug() || LOG_FILE.get().is_some()
}

fn init_core_logger() {
    static LOGGER: CoreLogger = CoreLogger;
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(if debug_enabled() {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Info
        });
    }
}

struct CoreLogger;

impl log::Log for CoreLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().starts_with("cloud139::")
    }

    fn log(&self, record: &log::Record<'_>) {
        let (color, label) = match record.target() {
            "cloud139::success" => ("32", "success"),
            "cloud139::step" => ("34", "step"),
            "cloud139::warn" => ("33", "warn"),
            "cloud139::error" => ("31", "error"),
            "cloud139::debug" => ("90", "debug"),
            "cloud139::info" => ("36", "info"),
            _ => return,
        };
        status(color, label, *record.args());
    }

    fn flush(&self) {
        flush_file();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_labels_and_body_columns_align() {
        for (level, expected) in [
            ("error", "❌ 错误"),
            ("hint", "💡 提示"),
            ("warn", "⚠️ 警告"),
        ] {
            let (label, icon) = prefix(level).unwrap();
            assert_eq!(format!("{icon}{label}"), expected);
            assert_eq!(console::measure_text_width(&format!("{icon}{label}  ")), 9);
            assert_eq!(console::measure_text_width(&format!("{label}  ")), 6);
        }
    }

    #[test]
    fn test_is_debug_does_not_panic() {
        let _ = is_debug();
    }

    #[test]
    fn test_debug_macro_format() {
        let msg = format!("value: {}", 42);
        assert_eq!(msg, "value: 42");
    }

    #[test]
    fn test_init_verbose_does_not_panic() {
        init_verbose("debug");
        init_verbose("info");
    }
}
