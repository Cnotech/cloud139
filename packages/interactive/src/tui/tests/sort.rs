use super::*;
use cloud139::list::ListOrder::{self, *};
use crossterm::event::KeyCode::*;

fn directory() -> App {
    let mut app = online(false);
    let id = app.files.id;
    page(&mut app, id, 1, vec![item(1), item(2)], true);
    app.take_requests();
    app
}

fn request(app: &mut App, expected: ListOrder, number: u32) -> u64 {
    let requests = app.take_requests();
    let [
        Request::Browse {
            view,
            query: View::Directory(_),
            order,
            page,
            ..
        },
    ] = &requests[..]
    else {
        panic!("应只请求一次目录");
    };
    assert_eq!((*order, *page), (expected, number));
    *view
}

#[test]
fn sort_menu_keeps_focus_on_failure_and_ignores_cancelled_pages() {
    let mut app = directory();
    let original = app.files.id;
    key(&mut app, Char('?'));
    assert!(cells(&render(&mut app, 80, 24)).contains("s排序方式"));
    key(&mut app, Esc);
    key(&mut app, F(10));
    key(&mut app, Char('s'));
    assert_row_spacing(
        &mut app,
        &["名称升序", "名称降序", "修改时间升序", "修改时间降序"],
    );
    let menu = cells(&render(&mut app, 80, 24));
    assert!(menu.contains("›修改时间降序✓") && menu.contains("Esc关闭"));
    key(&mut app, Char('1'));
    assert_eq!(cells(&render(&mut app, 80, 24)), menu);
    key(&mut app, Enter);
    assert!(app.dialogs.is_empty() && app.take_requests().is_empty());
    key(&mut app, Char('s'));
    key(&mut app, Home);
    assert!(app.take_requests().is_empty());
    key(&mut app, Enter);
    let first = request(&mut app, NameAsc, 1);
    assert!(cells(&render(&mut app, 80, 24)).contains("正在排序"));
    key(&mut app, Enter);
    assert!(app.take_requests().is_empty());
    key(&mut app, Esc);
    page(&mut app, first, 1, vec![], false);
    assert_eq!(app.files.id, original);
    key(&mut app, Char('s'));
    render(&mut app, 80, 24);
    click(&mut app, Hit::DialogButton(1));
    let second = request(&mut app, NameDesc, 1);
    app.receive(Event::PageError {
        view: second,
        message: "网络错误".into(),
    });
    let failed = cells(&render(&mut app, 80, 24));
    assert!(failed.contains("排序失败") && failed.contains("›名称降序"));
    assert_eq!(app.files.id, original);
    assert_eq!(app.files.order, ModifiedDesc);
    key(&mut app, Enter);
    let third = request(&mut app, NameDesc, 1);
    page(&mut app, third, 1, vec![item(2), item(1)], false);
    assert!(app.dialogs.is_empty());
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("名称↓") && text.contains("已按名称降序排列"));
    assert_eq!(app.files.items[0].id, item(2).id);
}

#[test]
fn sort_header_restarts_cursor_and_preserves_selection_across_pages() {
    let mut app = directory();
    key(&mut app, Char(' '));
    let old = app.files.id;
    key(&mut app, End);
    key(&mut app, Enter);
    assert_eq!(request(&mut app, ModifiedDesc, 2), old);
    let text = cells(&render(&mut app, 100, 30));
    assert!(text.contains("修改时间↓") && !text.contains("s排序"));
    click(&mut app, Hit::Sort(NameAsc));
    let sorted = request(&mut app, NameAsc, 1);
    assert_ne!(old, sorted);
    assert_eq!(app.files.id, old);
    page(&mut app, sorted, 1, vec![item(2)], true);
    page(&mut app, old, 2, vec![item(3)], false);
    assert_eq!(app.files.items.len(), 1);
    assert!(app.files.checked.contains(&item(1).id));
    key(&mut app, F(10));
    assert!(
        matches!(app.dialogs.last(), Some(Dialog::Files(menu)) if menu.items.len()==1 && menu.items[0].id==item(1).id)
    );
    key(&mut app, Esc);
    key(&mut app, End);
    key(&mut app, Enter);
    assert_eq!(request(&mut app, NameAsc, 2), sorted);
    page(&mut app, sorted, 2, vec![item(1)], false);
    key(&mut app, F(10));
    assert!(
        matches!(app.dialogs.last(), Some(Dialog::Files(menu)) if menu.items.len()==1 && menu.items[0].id==item(1).id)
    );
    key(&mut app, Esc);
    for order in [NameDesc, ModifiedDesc, ModifiedAsc] {
        render(&mut app, 80, 24);
        click(&mut app, Hit::Sort(order));
        let id = request(&mut app, order, 1);
        page(&mut app, id, 1, vec![item(1)], false);
        assert_eq!(app.files.order, order);
    }
    app.files.items[0].name = "长".repeat(70);
    app.files.items[0].path.clear();
    assert!(cells(&render(&mut app, 80, 24)).contains("按修改时间↑"));
}

#[test]
fn sort_is_hidden_without_server_support_and_ignores_late_header_responses() {
    let mut app = directory();
    render(&mut app, 80, 24);
    click(&mut app, Hit::Sort(NameAsc));
    let delayed = request(&mut app, NameAsc, 1);
    key(&mut app, Char('4'));
    page(&mut app, delayed, 1, vec![], false);
    assert_eq!(app.files.order, ModifiedDesc);
    assert_eq!(app.files.items.len(), 2);
    key(&mut app, Char('1'));
    let mut legacy = connected(false, None);
    if let Event::Connected {
        directory_order, ..
    } = &mut legacy
    {
        *directory_order = false;
    }
    app.receive(legacy);
    key(&mut app, Char('s'));
    assert!(app.dialogs.is_empty());
    render(&mut app, 80, 24);
    assert!(!app.hits.iter().any(|(_, h)| matches!(h, Hit::Sort(_))));
    key(&mut app, F(10));
    assert!(!cells(&render(&mut app, 80, 24)).contains("排序方式"));
}

#[test]
fn clearing_sorted_selection_does_not_reselect_an_item_on_a_later_page() {
    let mut app = directory();
    key(&mut app, Char(' '));
    render(&mut app, 80, 24);
    click(&mut app, Hit::Sort(NameAsc));
    let view = request(&mut app, NameAsc, 1);
    page(&mut app, view, 1, vec![item(2)], true);
    key(&mut app, Esc);
    key(&mut app, End);
    key(&mut app, Enter);
    page(&mut app, view, 2, vec![item(1)], false);
    assert!(app.files.checked.is_empty());
}

#[test]
fn sort_follows_directory_navigation_only() {
    let mut app = directory();
    app.files.items[0].dir = true;
    key(&mut app, Enter);
    let child = request(&mut app, ModifiedDesc, 1);
    page(&mut app, child, 1, vec![], false);
    key(&mut app, Char('s'));
    key(&mut app, Home);
    key(&mut app, Enter);
    let child = request(&mut app, NameAsc, 1);
    page(&mut app, child, 1, vec![], false);
    key(&mut app, Backspace);
    let root = request(&mut app, NameAsc, 1);
    page(
        &mut app,
        root,
        1,
        vec![Item {
            dir: true,
            ..item(1)
        }],
        false,
    );
    key(&mut app, Enter);
    let child = request(&mut app, NameAsc, 1);
    page(&mut app, child, 1, vec![item(1)], false);
    key(&mut app, F(5));
    assert!(matches!(
        app.take_requests().as_slice(),
        [
            Request::Browse {
                order: NameAsc,
                page: 1,
                ..
            },
            Request::Quota
        ]
    ));
    app.files.query = View::Search {
        path: "/".into(),
        keyword: "报告".into(),
    };
    key(&mut app, Char('s'));
    assert!(app.dialogs.is_empty());
    render(&mut app, 80, 24);
    assert!(!app.hits.iter().any(|(_, h)| matches!(h, Hit::Sort(_))));
    key(&mut app, Char('4'));
    key(&mut app, Char('s'));
    assert!(app.dialogs.is_empty());
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Browse {
            query: View::Trash,
            order: ModifiedDesc,
            ..
        }]
    ));
}
