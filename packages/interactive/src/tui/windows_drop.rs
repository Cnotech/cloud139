use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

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
            self.pending = None;
            app.input(input);
            return;
        }
        if let Some(mut pending) = self.pending.take() {
            if let Event::Paste(_) = input {
                app.input(input);
                return;
            }
            if let Event::Key(key) = input {
                if key.code == KeyCode::Esc {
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
            return false;
        }
        match pending.kind {
            Kind::Letter => app.input(Event::Key(pending.key)),
            Kind::Candidate => app.windows_paths(&pending.text),
            _ => ambiguous(app),
        }
        true
    }
}

impl Pending {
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
    app.message = "无法识别拖入路径，请按 u 选择上传来源".into();
}
