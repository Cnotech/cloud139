use std::io::{self, Stdout};

use crossterm::{
    clipboard::CopyToClipboard,
    cursor::Show,
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
    style::Print,
    terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
    },
};
use ratatui::{Terminal, backend::CrosstermBackend};

use super::{app::App, screen};

struct Restore {
    saved_title: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableBracketedPaste);
        let _ = execute!(stdout, DisableMouseCapture);
        let _ = execute!(stdout, LeaveAlternateScreen);
        if self.saved_title {
            let _ = execute!(stdout, Print("\x1b[23;0t"));
        }
        let _ = execute!(stdout, Show);
        let _ = disable_raw_mode();
    }
}

pub(super) struct Session {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    title: String,
    _restore: Restore,
}

impl Session {
    pub(super) fn enter() -> io::Result<Self> {
        // 界面自己应用 NO_COLOR，并允许在设置中切换。
        crossterm::style::force_color_output(true);
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        // 在切换屏幕前保存图标和窗口标题，与 SetTitle 的作用范围一致。
        #[cfg(windows)]
        let ansi = crossterm::ansi_support::supports_ansi();
        #[cfg(not(windows))]
        let ansi = true;
        let restore = Restore {
            saved_title: ansi && execute!(stdout, Print("\x1b[22;0t")).is_ok(),
        };
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        let terminal = Terminal::new(CrosstermBackend::new(stdout))?;
        Ok(Self {
            terminal,
            title: String::new(),
            _restore: restore,
        })
    }

    pub(super) fn copy_path(&mut self, path: String) -> io::Result<()> {
        execute!(
            self.terminal.backend_mut(),
            CopyToClipboard::to_clipboard_from(path)
        )
    }

    pub(super) fn draw(&mut self, app: &mut App) -> io::Result<()> {
        let title = app.terminal_title();
        if self.title != title {
            // 设置标题失败不影响交互，也不在每帧重试。
            let _ = execute!(self.terminal.backend_mut(), SetTitle(title.as_ref()));
            self.title = title.into_owned();
        }
        screen::draw(&mut self.terminal, app)
    }
}
