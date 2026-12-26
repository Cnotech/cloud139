use super::*;

#[test]
fn search_location_loads_only_the_pages_needed_and_returns_to_search() {
    let mut app = online(true);
    let view = app.files.id;
    page(&mut app, view, 1, Vec::new(), false);
    app.take_requests();
    key(&mut app, KeyCode::Char('/'));
    app.input(Input::Paste("报告".into()));
    key(&mut app, KeyCode::Enter);
    let search = app.files.id;
    assert!(
        matches!(&app.take_requests()[..], [Request::Browse { query: View::Search { keyword, .. }, .. }] if keyword == "报告")
    );
    let result = Item {
        id: "search:temp:1".into(),
        path: "/项目/报告.txt".into(),
        name: "报告.txt".into(),
        ..Item::default()
    };
    page(&mut app, search, 1, vec![result.clone()], false);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::F(10));
    key(&mut app, KeyCode::Char('p'));
    assert_eq!(app.clipboard.take().as_deref(), Some("/项目/报告.txt"));
    app.copy_notice(
        super::super::app::NoticeKind::Success,
        "已向终端请求复制路径",
    );
    assert!(app.dialogs.is_empty());
    assert!(app.take_requests().is_empty());
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Char('l'));
    let location = app.files.id;
    assert!(
        matches!(&app.take_requests()[..], [Request::Browse { view, query: View::Directory(path), page: 1, directory_id: None, .. }] if *view == location && path == "/项目")
    );
    page(&mut app, location, 1, vec![item(1)], true);
    assert!(
        matches!(&app.take_requests()[..], [Request::Browse { view, page: 2, .. }] if *view == location)
    );
    let actual = Item {
        id: "actual-id".into(),
        ..result
    };
    page(&mut app, location, 2, vec![actual.clone()], true);
    assert!(app.take_requests().is_empty());
    assert_eq!(app.files.cursor.index, 2);
    assert_eq!(app.files.items[1], actual);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(app.files.id, search);
    assert_eq!(app.files.cursor.index, 1);
    assert!(app.files.checked.contains("search:temp:1"));
}

#[test]
fn opening_a_search_folder_resolves_its_path() {
    let mut app = online(true);
    let root = app.files.id;
    page(&mut app, root, 1, vec![], false);
    key(&mut app, KeyCode::Char('/'));
    app.input(Input::Paste("目录".into()));
    key(&mut app, KeyCode::Enter);
    let search = app.files.id;
    page(
        &mut app,
        search,
        1,
        vec![Item {
            dir: true,
            id: "search:1:1:0".into(),
            path: "/项目/目录".into(),
            name: "目录".into(),
            ..Default::default()
        }],
        false,
    );
    app.take_requests();
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.take_requests().as_slice(),
        [Request::Browse{query:View::Directory(path),directory_id:None,..}] if path=="/项目/目录"));
}
