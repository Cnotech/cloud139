//! 用 OSC 9;4 向终端模拟器报告整条命令的状态，独立于终端内的进度框。
use std::io::{self, Write};
use std::time::{Duration, Instant};

const DELAY: Duration = Duration::from_millis(180);
// 部分终端会自动隐藏长时间未更新的进度。
const KEEPALIVE: Duration = Duration::from_secs(10);
const CLEAR: &[u8] = b"\x1b]9;4;0;0\x07";

fn supported(env: impl Fn(&str) -> String) -> bool {
    let term = env("TERM");
    if term == "dumb"
        || term.starts_with("screen")
        || term.starts_with("tmux")
        || !env("TMUX").is_empty()
        || !env("STY").is_empty()
    {
        return false;
    }
    match env("TERM_PROGRAM").as_str() {
        // 旧版 iTerm2 会把 OSC 9 当作桌面通知。
        "iTerm.app" => {
            let version = env("TERM_PROGRAM_VERSION");
            let mut parts = version
                .split('.')
                .map(|part| part.parse::<u32>().unwrap_or(0));
            let mut next = || parts.next().unwrap_or(0);
            (next(), next(), next()) >= (3, 6, 6)
        }
        "ghostty" | "WezTerm" => true,
        "" => {
            term == "xterm-ghostty"
                || !env("WEZTERM_PANE").is_empty()
                || !env("WT_SESSION").is_empty()
                || env("ConEmuANSI") == "ON"
        }
        _ => false,
    }
}

pub(super) struct TerminalProgress<W: Write = io::Stderr> {
    output: W,
    last: Option<(Option<u8>, Instant)>,
    started: Instant,
}

impl TerminalProgress {
    pub(super) fn detect() -> Option<Self> {
        supported(|key| std::env::var(key).unwrap_or_default()).then(|| Self {
            output: io::stderr(),
            last: None,
            started: Instant::now(),
        })
    }
}

impl<W: Write> TerminalProgress<W> {
    pub(super) fn update(&mut self, percent: Option<u8>, now: Instant) {
        if now.duration_since(self.started) < DELAY
            || self
                .last
                .is_some_and(|(value, at)| value == percent && now.duration_since(at) < KEEPALIVE)
        {
            return;
        }
        let state = if percent.is_some() { 1 } else { 3 };
        self.send(state, percent.unwrap_or(0));
        self.last = Some((percent, now));
    }

    fn send(&mut self, state: u8, value: u8) {
        let _ = self
            .output
            .write_all(format!("\x1b]9;4;{state};{value}\x07").as_bytes());
    }

    pub(super) fn finish(mut self, success: bool) {
        if let Some((percent, _)) = self.last {
            if !success {
                self.send(2, percent.unwrap_or(0));
            } else if percent.is_some_and(|value| value < 100) {
                // 最后一个文件可能在两次刷新之间传完。
                self.send(1, 100);
            }
        }
    }
}

impl<W: Write> Drop for TerminalProgress<W> {
    fn drop(&mut self) {
        if self.last.is_some() {
            let _ = self.output.write_all(CLEAR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supports(vars: &[(&str, &str)]) -> bool {
        supported(|key| {
            vars.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, value)| value.to_string())
                .unwrap_or_default()
        })
    }

    #[test]
    fn detects_terminals_without_sending_notifications_to_old_iterm() {
        for marker in [
            ("TERM_PROGRAM", "ghostty"),
            ("TERM_PROGRAM", "WezTerm"),
            ("TERM", "xterm-ghostty"),
            ("WT_SESSION", "id"),
            ("ConEmuANSI", "ON"),
            ("WEZTERM_PANE", "0"),
        ] {
            assert!(supports(&[marker]));
            assert!(!supports(&[("TERM", "dumb"), marker]));
            assert!(!supports(&[("TMUX", "session"), marker]));
        }
        for (version, expected) in [
            ("", false),
            ("3.6.5", false),
            ("3.6.6", true),
            ("3.10.0", true),
        ] {
            assert_eq!(
                supports(&[
                    ("TERM_PROGRAM", "iTerm.app"),
                    ("TERM_PROGRAM_VERSION", version)
                ]),
                expected
            );
        }
        assert!(!supports(&[("TERM", "xterm-256color")]));
        assert!(!supports(&[("TERM_PROGRAM", "Apple_Terminal")]));
        assert!(!supports(&[
            ("TERM", "screen-256color"),
            ("WT_SESSION", "id")
        ]));
    }

    #[test]
    fn delays_deduplicates_refreshes_and_clears_progress() {
        let started = Instant::now();
        let mut bytes = Vec::new();
        let mut bar = TerminalProgress {
            output: &mut bytes,
            last: None,
            started,
        };
        bar.update(None, started);
        bar.update(None, started + DELAY);
        bar.update(None, started + DELAY + Duration::from_secs(1));
        bar.update(None, started + DELAY + KEEPALIVE);
        bar.update(Some(42), started + DELAY + KEEPALIVE);
        bar.finish(true);
        assert_eq!(
            bytes,
            b"\x1b]9;4;3;0\x07\x1b]9;4;3;0\x07\x1b]9;4;1;42\x07\x1b]9;4;1;100\x07\x1b]9;4;0;0\x07"
        );
    }

    #[test]
    fn short_commands_are_silent_and_failure_or_cancellation_clears() {
        let started = Instant::now();
        let mut bytes = Vec::new();
        let mut bar = TerminalProgress {
            output: &mut bytes,
            last: None,
            started,
        };
        bar.update(None, started);
        bar.finish(false);
        assert!(bytes.is_empty());
        let mut bar = TerminalProgress {
            output: &mut bytes,
            last: None,
            started,
        };
        bar.update(Some(17), started + DELAY);
        bar.finish(false);
        assert_eq!(bytes, b"\x1b]9;4;1;17\x07\x1b]9;4;2;17\x07\x1b]9;4;0;0\x07");
        bytes.clear();
        let mut bar = TerminalProgress {
            output: &mut bytes,
            last: None,
            started,
        };
        bar.update(None, started + DELAY);
        drop(bar);
        assert_eq!(bytes, b"\x1b]9;4;3;0\x07\x1b]9;4;0;0\x07");
    }
}
