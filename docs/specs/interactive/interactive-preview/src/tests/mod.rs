mod directory;
mod layout;
mod trash;

use crate::{
    app::{App, Target, Zone},
    model::{Row, View},
    ui,
};
use crossterm::event::{
    KeyCode::*, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{Terminal, backend::TestBackend};

fn draw(app: &mut App, width: u16) {
    let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
    terminal.draw(|f| ui::draw(f, app)).unwrap();
}

fn press(app: &mut App, key: crossterm::event::KeyCode) {
    app.key(KeyEvent::new(key, KeyModifiers::NONE));
}

fn click(app: &mut App, target: impl Fn(Target) -> bool) {
    let &(rect, _) = app.hits.iter().find(|(_, t)| target(*t)).unwrap();
    app.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x + rect.width / 2,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    });
}

#[test]
fn navigation_switches_focus_without_losing_file_position() {
    let mut app = App::new();
    let focus = app.drive.view.focus;
    press(&mut app, Left);
    assert!(app.zone == Zone::Nav);
    press(&mut app, Down);
    assert!(app.zone == Zone::Nav && app.page == 1);
    press(&mut app, Down);
    assert!(app.zone == Zone::Nav && app.page == 2);
    press(&mut app, Up);
    assert!(app.zone == Zone::Nav && app.page == 1);
    press(&mut app, Right);
    assert!(app.zone == Zone::Main && app.page == 1);
    draw(&mut app, 100);
    click(&mut app, |t| matches!(t, Target::Navigation(Some(0))));
    assert!(app.zone == Zone::Nav && app.page == 0);
    press(&mut app, Enter);
    assert!(app.zone == Zone::Main);
    assert_eq!(app.drive.view.focus, focus);
    draw(&mut app, 80);
    press(&mut app, Left);
    assert_eq!(app.modal.as_ref().unwrap().title, "菜单");
    press(&mut app, Down);
    press(&mut app, Right);
    assert!(app.modal.is_none() && app.page == 1);
}

#[test]
fn enter_uses_focused_file_without_changing_batch_selection() {
    let mut app = App::new();
    let selected = app.drive.selected.clone();
    press(&mut app, Down);
    press(&mut app, Enter);
    let modal = app.modal.as_ref().unwrap();
    assert_eq!(modal.title, "文件操作");
    assert_eq!(modal.lines[0], "预算表.xlsx");
    press(&mut app, Enter);
    assert_eq!(app.modal.as_ref().unwrap().lines[0], "/项目/预算表.xlsx");
    press(&mut app, Esc);
    press(&mut app, Enter);
    press(&mut app, Down);
    press(&mut app, Enter);
    press(&mut app, F(9));
    assert_eq!(app.jobs.last().unwrap().name, "预算表.xlsx");
    assert_eq!(app.drive.selected, selected);
    press(&mut app, Char('d'));
    assert_eq!(app.modal.unwrap().targets[0].path, "/项目/会议记录.txt");
}

#[test]
fn download_prefills_working_directory_and_respects_session_settings() {
    let mut app = App::new();
    let cwd = std::env::current_dir().unwrap().display().to_string();
    press(&mut app, Char('d'));
    assert_eq!(directory::picker(&app).path, cwd);
    press(&mut app, Char('e'));
    app.paste("one-off");
    press(&mut app, Enter);
    press(&mut app, F(9));
    assert_eq!(
        app.jobs.last().unwrap().dest,
        std::path::Path::new(&cwd)
            .join("one-off")
            .display()
            .to_string()
    );

    // 通过文件菜单下载时，上一次的临时改动不应成为默认值。
    press(&mut app, Enter);
    press(&mut app, Char('d'));
    assert_eq!(directory::picker(&app).path, cwd);
    press(&mut app, Esc);

    app.open(4);
    press(&mut app, Down);
    press(&mut app, Enter);
    assert_eq!(app.modal.as_ref().unwrap().input.as_ref(), Some(&cwd));
    app.paste("/custom");
    press(&mut app, Enter);
    app.open(0);
    press(&mut app, Char('d'));
    assert_eq!(directory::picker(&app).path, format!("{cwd}/custom"));
}

#[test]
fn parent_is_not_a_file_and_does_not_affect_paging() {
    let mut app = App::new();
    draw(&mut app, 100);
    assert_eq!(app.drive.count(), 100);
    assert_eq!(app.drive.row(0), Some(Row::Parent));
    assert_eq!(app.drive.row(101), Some(Row::More));
    assert!(!app.hits.iter().any(|(_, t)| matches!(t, Target::Check(0))));
    press(&mut app, Home);
    press(&mut app, Char(' '));
    assert_eq!(app.drive.selected.len(), 1);
    press(&mut app, End);
    press(&mut app, Enter);
    assert_eq!(app.drive.count(), 200);
    assert_eq!(app.drive.current().unwrap().name(), "项目日报_081.md");
    press(&mut app, Home);
    press(&mut app, Down);
    press(&mut app, Enter);
    assert_eq!(app.drive.view.dir, "/项目/设计素材");
    draw(&mut app, 100);
    click(&mut app, |t| matches!(t, Target::Row(0)));
    assert_eq!(app.drive.view.dir, "/项目");
    assert_eq!(app.drive.count(), 200);
    assert_eq!(app.drive.current().unwrap().name(), "设计素材");
    press(&mut app, Home);
    press(&mut app, Enter);
    assert_eq!(app.drive.view.display_dir(), "/");
    assert!(matches!(app.drive.row(0), Some(Row::Item(_))));
}

#[test]
fn double_click_and_parent_work_after_search() {
    let mut app = App::new();
    let mut view = View::new("");
    view.query = "设计素材".into();
    app.drive.go(view);
    assert!(matches!(app.drive.row(0), Some(Row::Item(_))));
    press(&mut app, Enter);
    draw(&mut app, 80);
    for _ in 0..2 {
        click(&mut app, |t| matches!(t, Target::Row(1)));
    }
    assert_eq!(app.modal.as_ref().unwrap().lines[0], "说明.txt");
    press(&mut app, Esc);
    press(&mut app, Home);
    press(&mut app, Enter);
    assert_eq!(app.drive.view.dir, "/项目");
    assert!(app.drive.view.query.is_empty());
}
