pub(crate) use log::Level;

pub(crate) fn emit(level: Level, label: &str, message: std::fmt::Arguments<'_>) {
    log::log!(target: label, level, "{message}");
}

macro_rules! info {
    ($($arg:tt)*) => {
        $crate::utils::logger::emit($crate::utils::logger::Level::Info, "cloud139::info", format_args!($($arg)*))
    };
}

macro_rules! success {
    ($($arg:tt)*) => {
        $crate::utils::logger::emit($crate::utils::logger::Level::Info, "cloud139::success", format_args!($($arg)*))
    };
}

macro_rules! log_warn {
    ($($arg:tt)*) => {
        $crate::utils::logger::emit($crate::utils::logger::Level::Warn, "cloud139::warn", format_args!($($arg)*))
    };
}

macro_rules! error {
    ($($arg:tt)*) => {
        $crate::utils::logger::emit($crate::utils::logger::Level::Error, "cloud139::error", format_args!($($arg)*))
    };
}

macro_rules! step {
    ($($arg:tt)*) => {
        $crate::utils::logger::emit($crate::utils::logger::Level::Info, "cloud139::step", format_args!($($arg)*))
    };
}

macro_rules! debug {
    ($($arg:tt)*) => {
        $crate::utils::logger::emit($crate::utils::logger::Level::Debug, "cloud139::debug", format_args!($($arg)*))
    };
}

pub(crate) use {debug, error, info, log_warn as warn, step, success};
