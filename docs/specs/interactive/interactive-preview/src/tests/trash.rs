use super::*;
use crate::model::Item;

#[test]
fn detail_actions_are_scoped_and_cancel_returns_to_details() {
    let mut app = App::new();
    app.open(3);
    for key in [Char(' '), End, Enter, Delete, Delete] {
        press(&mut app, key);
    }
    let m = app.modal.as_ref().unwrap();
    assert_eq!(m.buttons[m.choice], "取消");
    assert_eq!(m.targets.len(), 1);
    assert_eq!(m.targets[0].name(), "演示录屏.mov");
    press(&mut app, Enter);
    assert_eq!(app.modal.as_ref().unwrap().title, "回收站详情");
    assert_eq!(app.drive.trash.len(), 4);
    press(&mut app, Char('r'));
    press(&mut app, F(9));
    assert_eq!(app.drive.trash.len(), 3);
    assert!(app.drive.trash[0].checked);
    assert!(
        app.drive
            .files
            .iter()
            .any(|item| item.path == "/项目/演示录屏.mov")
    );
    assert_eq!(app.cursor, 2);
}

#[test]
fn checked_rows_use_record_ids_and_cannot_accidentally_empty_trash() {
    let mut app = App::new();
    app.open(3);
    app.drive.trash[2].item = app.drive.trash[0].item.clone();
    draw(&mut app, 100);
    click(&mut app, |t| matches!(t, Target::Check(0)));
    press(&mut app, Down);
    press(&mut app, Char(' '));
    press(&mut app, Char('c'));
    assert!(app.modal.is_none());
    assert_eq!(app.tools().len(), 2);
    press(&mut app, Tab);
    press(&mut app, Right);
    press(&mut app, Enter);
    assert_eq!(app.modal.as_ref().unwrap().trash_ids, [1, 2]);
    press(&mut app, Esc);
    assert!(app.drive.trash[0].checked);
    press(&mut app, Delete);
    press(&mut app, F(9));
    assert_eq!(app.drive.trash.len(), 2);
    assert_eq!(app.drive.trash[0].id, 3);
    assert!(app.drive.trash.iter().all(|e| !e.checked));
}

#[test]
fn restoring_a_removed_directory_includes_children_and_preserves_conflicts() {
    let mut app = App::new();
    let folder = Item::new("/项目/设计素材", "-");
    app.drive
        .change("移入回收站", "", std::slice::from_ref(&folder))
        .unwrap();
    assert!(
        !app.drive
            .files
            .iter()
            .any(|f| f.path == "/项目/设计素材/说明.txt")
    );
    app.drive.insert(folder);
    app.open(3);
    for key in [End, Char(' '), Up, Char(' '), Char('r'), F(9)] {
        press(&mut app, key);
    }
    assert!(app.modal.as_ref().unwrap().error.contains("同名"));
    assert_eq!(app.drive.trash.len(), 5);
    assert!(
        !app.drive
            .files
            .iter()
            .any(|f| f.path == "/项目/演示录屏.mov")
    );
    press(&mut app, Esc);
    app.drive.files.retain(|f| f.path != "/项目/设计素材");
    press(&mut app, Char('r'));
    press(&mut app, F(9));
    assert_eq!(app.drive.trash.len(), 3);
    assert!(
        app.drive
            .files
            .iter()
            .any(|f| f.path == "/项目/设计素材/说明.txt")
    );
    assert!(
        app.drive
            .files
            .iter()
            .any(|f| f.path == "/项目/演示录屏.mov")
    );
}

#[test]
fn empty_trash_requires_an_unchanged_scope_and_explicit_confirmation() {
    let mut app = App::new();
    app.open(3);
    press(&mut app, Char('c'));
    press(&mut app, Enter);
    assert_eq!(app.drive.trash.len(), 4);
    draw(&mut app, 80);
    click(&mut app, |t| matches!(t, Target::Key(Char('c'))));
    app.drive
        .change(
            "移入回收站",
            "",
            &[Item::new("/项目/会议记录.txt", "16 KB")],
        )
        .unwrap();
    press(&mut app, F(9));
    assert_eq!(app.drive.trash.len(), 5);
    assert!(app.message.contains("已变化"));
    press(&mut app, Char('c'));
    press(&mut app, F(9));
    assert!(app.drive.trash.is_empty() && app.tools().is_empty());
    for key in [Enter, Delete, Char('c'), Char('r'), Char(' ')] {
        press(&mut app, key);
    }
    assert!(app.modal.is_none());
    draw(&mut app, 80);
}
