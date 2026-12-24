use std::io::{self, Stdout};

use crossterm::{
    clipboard::CopyToClipboard,
    cursor::Show,
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{Terminal, backend::CrosstermBackend};

use super::{app::App, screen};

struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableBracketedPaste);
        let _ = execute!(stdout, DisableMouseCapture);
        let _ = execute!(stdout, LeaveAlternateScreen);
        let _ = execute!(stdout, Show);
        let _ = disable_raw_mode();
    }
}

pub(super) struct Session {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    _restore: Restore,
}

impl Session {
    pub(super) fn enter() -> io::Result<Self> {
        // 界面自己应用 NO_COLOR，并允许在设置中切换。
        crossterm::style::force_color_output(true);
        enable_raw_mode()?;
        let restore = Restore;
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        let terminal = Terminal::new(CrosstermBackend::new(stdout))?;
        Ok(Self {
            terminal,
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
        self.terminal.draw(|frame| screen::draw(frame, app))?;
        Ok(())
    }
}
