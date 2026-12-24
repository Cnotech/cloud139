use super::*;

pub(super) fn picker(app: &App) -> &crate::directory::Directory {
    app.modal.as_ref().unwrap().directory.as_ref().unwrap()
}

fn upload(app: &App) -> &crate::upload::Upload {
    app.modal.as_ref().unwrap().upload.as_ref().unwrap()
}

#[test]
fn cloud_picker_browses_folders_and_commits_only_the_current_path() {
    for key in [Char('c'), Char('m')] {
        let mut app = App::new();
        press(&mut app, Enter);
        press(&mut app, key);
        let original = app.drive.view.focus;
        assert!(!picker(&app).has_parent());
        assert!(picker(&app).rows.iter().all(|p| {
            app.drive
                .files
                .iter()
                .any(|f| f.folder() && f.path == p.to_string_lossy())
        }));
        press(&mut app, Enter);
        assert_eq!(picker(&app).path, "/项目");
        press(&mut app, F(9));
        assert!(!app.modal.as_ref().unwrap().error.is_empty());
        press(&mut app, Left);
        let i = picker(&app)
            .rows
            .iter()
            .position(|p| p.ends_with("照片"))
            .unwrap();
        draw(&mut app, 80);
        click(&mut app, |t| matches!(t, Target::DirectoryRow(n) if n == i));
        assert_eq!(picker(&app).path, "/照片");
        assert_eq!(picker(&app).rows.len(), 1);
        assert_eq!(app.drive.view.focus, original);
        assert!(
            !app.drive
                .files
                .iter()
                .any(|f| f.path == "/照片/会议记录.txt")
        );
        press(&mut app, F(9));
        assert!(app.modal.is_none());
        assert!(
            app.drive
                .files
                .iter()
                .any(|f| f.path == "/照片/会议记录.txt")
        );
        assert_eq!(
            app.drive
                .files
                .iter()
                .any(|f| f.path == "/项目/会议记录.txt"),
            key == Char('c')
        );
    }
}

#[test]
fn manual_paths_validate_then_locate_without_committing() {
    let mut app = App::new();
    press(&mut app, F(10));
    press(&mut app, Char('m'));
    press(&mut app, Char('e'));
    app.paste("/照片/冬日街景.jpg");
    press(&mut app, Enter);
    assert!(!app.modal.as_ref().unwrap().error.is_empty());
    press(&mut app, Esc);
    assert_eq!(picker(&app).path, "/");
    press(&mut app, Char('e'));
    app.paste("/项目/设计素材/");
    press(&mut app, F(9));
    assert_eq!(picker(&app).path, "/项目/设计素材");
    press(&mut app, Backspace);
    assert_eq!(picker(&app).path, "/项目");
    press(&mut app, Enter);
    assert_eq!(picker(&app).path, "/项目/设计素材");
    press(&mut app, Esc);
    assert!(app.drive.selected.contains("/项目/会议记录.txt"));
}

#[test]
fn upload_keeps_sources_and_checks_conflicts_again_after_retargeting() {
    let mut app = App::new();
    let before = app.jobs.len();
    for key in [Char('u'), End, Char(' '), Char('e')] {
        press(&mut app, key);
    }
    app.paste("../Pictures");
    press(&mut app, Enter);
    assert_eq!(upload(&app).local.view.dir, "/Users/demo/Pictures");
    press(&mut app, Char('t'));
    press(&mut app, Left);
    draw(&mut app, 100);
    click(&mut app, |t| matches!(t, Target::Key(Esc)));
    assert_eq!(upload(&app).dest, "/项目");
    press(&mut app, Char('u'));
    assert!(upload(&app).review[0].skip);
    press(&mut app, Char('t'));
    press(&mut app, Char('e'));
    app.paste("/照片");
    press(&mut app, Enter);
    press(&mut app, F(9));
    assert_eq!(upload(&app).dest, "/照片");
    assert!(!upload(&app).review[0].conflict);
    assert_eq!(app.jobs.len(), before);
    press(&mut app, F(9));
    assert_eq!(app.jobs.last().unwrap().dest, "/照片");
    assert_eq!(app.jobs.last().unwrap().name, "预算表.xlsx");
}

#[test]
fn download_browses_server_folders_without_changing_the_default() {
    let mut app = App::new();
    let base = app.download_dir.clone();
    let before = app.jobs.len();
    press(&mut app, Char('d'));
    press(&mut app, Enter);
    let target = picker(&app).path.clone();
    assert_eq!(
        std::path::Path::new(&target).parent(),
        Some(std::path::Path::new(&base))
    );
    press(&mut app, Left);
    assert_eq!(picker(&app).path, base);
    press(&mut app, Enter);
    assert_eq!(app.jobs.len(), before);
    press(&mut app, Tab);
    press(&mut app, Enter);
    assert_eq!(app.jobs.last().unwrap().dest, target);
    assert_eq!(app.download_dir, base);
}
