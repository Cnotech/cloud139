mod app;
mod dialog;
mod directory;
mod model;
#[cfg(test)]
mod tests;
mod trash;
mod ui;
mod upload;

use app::App;
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode, KeyEventKind, KeyModifiers,
    },
    execute,
};
use std::io;

fn main() -> io::Result<()> {
    // 由应用读取 NO_COLOR 并控制配色，允许在设置页即时切换。
    crossterm::style::force_color_output(true);
    ratatui::run(|terminal| {
        execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
        let result = run(terminal);
        execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste)?;
        result
    })
}

fn run(terminal: &mut ratatui::DefaultTerminal) -> io::Result<()> {
    let mut app = App::new();
    // 进度停留在设计稿的示例值，方便反复对照。
    app.open(1);
    loop {
        terminal.draw(|frame| ui::draw(frame, &mut app))?;
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    break;
                }
                app.key(key);
            }
            Event::Mouse(mouse) => app.mouse(mouse),
            Event::Paste(text) => app.paste(&text),
            _ => {}
        }
        if app.quit {
            break;
        }
    }
    Ok(())
}
