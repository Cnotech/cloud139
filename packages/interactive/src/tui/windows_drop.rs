use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind};

use super::app::{App, Page};

const PREFIX_TIMEOUT: Duration = Duration::from_millis(45);
const PATH_TIMEOUT: Duration = Duration::from_millis(120);
const MAX_TEXT: usize = 32 * 1024;

#[derive(Default)]
pub(super) struct WindowsDrop {
    pending: Option<Pending>,
}

struct Pending {
    text: String,
    kind: Kind,
    key: KeyEvent,
    last: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Letter,
    Drive,
    Backslash,
    Candidate,
    Unclear,
}

impl WindowsDrop {
    pub(super) fn input(&mut self, app: &mut App, input: Event, now: Instant) {
        let eligible = app.ready()
            && app.page == Page::Files
            && !app.nav
            && !app.small
            && app.dialogs.is_empty();
        if !eligible {
            if let Some(pending) = self.pending.take() {
                pending.diagnose(now, "inactive");
            }
            app.input(input);
            return;
        }
        if let Some(mut pending) = self.pending.take() {
            // Windows Terminal 拖入时可能穿插焦点变化和鼠标移动。保留路径和最后一次文本输入时间。
            if matches!(input, Event::FocusGained | Event::FocusLost)
                || matches!(input, Event::Mouse(mouse) if mouse.kind == MouseEventKind::Moved)
            {
                self.pending = Some(pending);
                return;
            }
            if let Event::Paste(_) = input {
                pending.diagnose(now, "paste");
                app.input(input);
                return;
            }
            if let Event::Key(key) = input {
                if key.code == KeyCode::Esc {
                    pending.diagnose(now, "escape");
                    return;
                }
                if let Some(ch) = plain_character(key) {
                    pending.push(ch, now);
                    self.pending = Some(pending);
                    return;
                }
                if matches!(pending.kind, Kind::Candidate | Kind::Unclear) {
                    // 粘贴中的回车或终端序列可以是数据。等待成组文本完成后再解析上传来源。
                    if key.code == KeyCode::Enter && pending.text.len() < MAX_TEXT {
                        pending.text.push('\n');
                    } else {
                        if pending.kind == Kind::Candidate {
                            pending.diagnose(now, "non_text_key");
                        }
                        pending.kind = Kind::Unclear;
                    }
                    pending.last = now;
                    self.pending = Some(pending);
                    return;
                }
            }
            if pending.kind == Kind::Letter {
                app.input(Event::Key(pending.key));
            } else {
                pending.diagnose(
                    now,
                    match input {
                        Event::Mouse(mouse) => match mouse.kind {
                            MouseEventKind::Drag(_) => "mouse_drag",
                            MouseEventKind::Up(_) => "mouse_up",
                            MouseEventKind::Down(_) => "mouse_down",
                            _ => "mouse_scroll",
                        },
                        _ => "non_text_key",
                    },
                );
                ambiguous(app);
            }
        }
        if let Event::Key(key) = input
            && let Some(ch) = plain_character(key)
        {
            let kind = match ch {
                'A'..='Z' | 'a'..='z' => Some(Kind::Letter),
                '\\' => Some(Kind::Backslash),
                '"' | '\'' => Some(Kind::Candidate),
                _ => None,
            };
            if let Some(kind) = kind {
                self.pending = Some(Pending {
                    text: ch.to_string(),
                    kind,
                    key,
                    last: now,
                });
                return;
            }
        }
        app.input(input);
    }

    pub(super) fn flush(&mut self, app: &mut App, now: Instant) -> bool {
        let Some(pending) = &self.pending else {
            return false;
        };
        let timeout = if pending.kind == Kind::Letter {
            PREFIX_TIMEOUT
        } else {
            PATH_TIMEOUT
        };
        if now.saturating_duration_since(pending.last) < timeout {
            return false;
        }
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if app.page != Page::Files || !app.ready() || !app.dialogs.is_empty() {
            pending.diagnose(now, "inactive");
            return false;
        }
        pending.diagnose(now, "timeout");
        match pending.kind {
            Kind::Letter => app.input(Event::Key(pending.key)),
            Kind::Candidate => app.windows_paths(&pending.text),
            _ => ambiguous(app),
        }
        true
    }
}

impl Pending {
    // 只记录输入状态和事件类型，不能输出按键、路径或粘贴原文。
    fn diagnose(&self, now: Instant, trigger: &'static str) {
        let state = match self.kind {
            Kind::Letter => return,
            Kind::Drive => "drive",
            Kind::Backslash => "backslash",
            Kind::Candidate => "candidate",
            Kind::Unclear => "unclear",
        };
        log::debug!(target: "cloud139::debug",
            "检查 Windows 拖入输入 event=windows_drop state={state} trigger={trigger} bytes={} idle_ms={}",
            self.text.len(), now.saturating_duration_since(self.last).as_millis());
    }

    fn push(&mut self, ch: char, now: Instant) {
        self.last = now;
        self.kind = match (self.kind, ch) {
            (Kind::Letter, ':') => Kind::Drive,
            (Kind::Drive, '\\' | '/') | (Kind::Backslash, '\\') => Kind::Candidate,
            (Kind::Candidate, _) if self.text.len() < MAX_TEXT => Kind::Candidate,
            _ => Kind::Unclear,
        };
        if self.kind != Kind::Unclear {
            self.text.push(ch);
        }
    }
}

fn plain_character(key: KeyEvent) -> Option<char> {
    if key.kind != KeyEventKind::Release
        && !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        && let KeyCode::Char(ch) = key.code
        && !ch.is_control()
    {
        return Some(ch);
    }
    None
}

fn ambiguous(app: &mut App) {
    app.notify(
        super::app::NoticeKind::Warning,
        "无法识别拖入路径，请按 u 选择上传来源",
    );
}
