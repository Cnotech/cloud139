use super::*;
use KeyCode::{Backspace, Char, Down, Enter, Esc, F, Left, Right, Tab};

fn keys(app: &mut App, codes: &[KeyCode]) {
    for &code in codes {
        key(app, code);
    }
}

fn listing(app: &mut App, expected: View, path: &str, items: Vec<Item>) {
    let requests = app.take_requests();
    let [
        Request::Browse {
            view,
            query,
            page: 1,
            ..
        },
    ] = requests.as_slice()
    else {
        panic!("应仅请求目录首页：{requests:?}")
    };
    assert_eq!(query, &expected);
    app.receive(Event::Page {
        view: *view,
        path: path.into(),
        page: 1,
        items,
        more: false,
        total: None,
    });
}

fn remote() -> App {
    let mut app = online(false);
    app.take_requests();
    let view = app.files.id;
    page(&mut app, view, 1, vec![], false);
    app
}

#[test]
fn uploading_from_scoped_search_requires_an_explicit_target_and_keeps_sources_on_back() {
    let mut app = remote();
    key(&mut app, Char('e'));
    app.input(Input::Paste("/a/../工程".into()));
    key(&mut app, Enter);
    listing(&mut app, View::Directory("/工程".into()), "/工程", vec![]);
    keys(&mut app, &[Char('/'), Tab, Enter]);
    assert!(app.message.contains("请输入搜索关键词"));
    app.input(Input::Paste("资料".into()));
    key(&mut app, Enter);
    listing(
        &mut app,
        View::Search {
            path: "/工程".into(),
            keyword: "资料".into(),
        },
        "/工程",
        vec![],
    );
    keys(&mut app, &[Char('u'), F(9)]);
    assert!(app.message.contains("等待目录验证"));
    let source = Item {
        path: "/home/x".into(),
        name: "x".into(),
        ..item(1)
    };
    listing(
        &mut app,
        View::Local(String::new()),
        "/home",
        vec![source.clone()],
    );
    key(&mut app, F(9));
    assert!(app.message.contains("请先勾选"));
    keys(&mut app, &[Enter, F(9)]);
    listing(&mut app, View::Directory("/工程".into()), "/工程", vec![]);
    assert!(cells(&render(&mut app, 100, 30)).contains("选择上传位置"));
    key(&mut app, Left);
    listing(&mut app, View::Directory("/".into()), "/", vec![]);
    key(&mut app, Esc);
    assert!(
        matches!(app.dialogs.last(),Some(Dialog::Picker(p)) if p.selected==[source.clone()] && p.cloud_target.is_none())
    );
    key(&mut app, F(9));
    listing(&mut app, View::Directory("/工程".into()), "/工程", vec![]);
    key(&mut app, F(9));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if d.sources==[source] && d.target=="/工程")
    );
}

#[test]
fn navigating_local_parents_by_key_and_mouse_preserves_checked_sources() {
    let mut app = remote();
    key(&mut app, Char('u'));
    let file = Item {
        path: "/home/sub/x".into(),
        ..item(1)
    };
    listing(
        &mut app,
        View::Local(String::new()),
        "/home/sub",
        vec![file],
    );
    keys(&mut app, &[Char(' '), Char(' '), Tab, Char(' '), Down]);
    assert!(matches!(app.dialogs.last(),Some(Dialog::Picker(p)) if p.selected.is_empty()));
    keys(&mut app, &[Enter, Backspace]);
    listing(&mut app, View::Local("/home".into()), "/home", vec![]);
    render(&mut app, 100, 30);
    click(&mut app, Hit::PickerRow(0));
    listing(&mut app, View::Local("/".into()), "/", vec![]);
    key(&mut app, F(9));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if d.sources.len()==1 && d.sources[0].path=="/home/sub/x")
    );
}

#[test]
fn multiline_source_entry_separates_locating_from_selecting_and_deduplicates() {
    let mut app = remote();
    key(&mut app, Char('u'));
    listing(&mut app, View::Local(String::new()), "/home", vec![]);
    key(&mut app, Char('e'));
    app.input(Input::Paste("a".into()));
    app.input(Input::Key(KeyEvent::new(Enter, KeyModifiers::SHIFT)));
    app.input(Input::Paste("b\nc\nb".into()));
    key(&mut app, F(8));
    assert!(app.message.contains("只能输入一条") && app.take_requests().is_empty());
    keys(&mut app, &[Enter, Char('v'), Down, Char(' ')]);
    render(&mut app, 100, 30);
    click(&mut app, Hit::PickerCheck(0));
    keys(&mut app, &[Enter, Char('e')]);
    app.input(Input::Paste("sub".into()));
    keys(&mut app, &[Tab, Right, Enter]);
    listing(
        &mut app,
        View::Local("/home/sub".into()),
        "/home/sub",
        vec![],
    );
    key(&mut app, F(9));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if d.sources.len()==1 && d.sources[0].path=="/home/c")
    );
}

#[test]
fn remote_input_rejects_client_uris_and_paths_for_the_wrong_host() {
    let mut app = remote();
    key(&mut app, Char('u'));
    listing(&mut app, View::Local(String::new()), "/home", vec![]);
    for (value, error) in [
        ("file:///local", "远程客户端"),
        (r"C:\local", "绝对路径"),
        ("", "至少输入"),
    ] {
        key(&mut app, Char('e'));
        app.input(Input::Paste(value.into()));
        key(&mut app, Enter);
        assert!(app.message.contains(error) && app.take_requests().is_empty());
        assert!(matches!(app.dialogs.last(),Some(Dialog::Input{value:text,..}) if text==value));
        key(&mut app, Esc);
    }
}

#[test]
fn malformed_paste_never_opens_a_preview_and_valid_file_uris_decode_once() {
    let mut app = online(true);
    app.take_requests();
    for raw in [
        "'a' b",
        "''",
        "a\tb",
        "https://example.invalid",
        "/a /b",
        "a file:///b",
        "a C:/b",
        "file://remote/x",
        "file:////server/share",
        "file:///x#y",
        "file:///x?y",
        "file:///x%",
        "file:///%FF",
        "file:///%0A",
        "'unclosed",
    ] {
        app.input(Input::Paste(raw.into()));
        assert!(
            app.dialogs.is_empty() && app.take_requests().is_empty(),
            "{raw}"
        );
        assert!(app.notice.take().unwrap().text.contains("格式不明确"));
    }
    let uri = if cfg!(windows) {
        "file://localhost/C:/a%20b%2520.txt"
    } else {
        "file://localhost/a%20b%2520.txt"
    };
    app.input(Input::Paste(uri.into()));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if d.sources.len()==1 && d.sources[0].name=="a b%20.txt")
    );
}

#[test]
fn sync_escape_steps_back_through_both_directions_without_directory_hints() {
    for direction in ['u', 'd'] {
        let mut app = remote();
        keys(&mut app, &[Char('3'), Char('n')]);
        assert!(cells(&render(&mut app, 80, 24)).contains("Esc取消"));
        key(&mut app, Char(direction));
        let local = View::Local(String::new());
        let cloud = View::Directory("/".into());
        let (source, target) = if direction == 'u' {
            (local, cloud)
        } else {
            (cloud, local)
        };
        listing(&mut app, source, "/source", vec![]);
        for (w, h) in [(80, 24), (100, 30)] {
            let text = cells(&render(&mut app, w, h));
            assert!(
                text.contains("Esc上一步")
                    && text.contains("F9下一步")
                    && !text.contains("Enter")
                    && !text.contains("退格"),
                "{text}"
            );
        }
        key(&mut app, Char('e'));
        assert!(cells(&render(&mut app, 80, 24)).contains("Esc上一步"));
        keys(&mut app, &[Esc, F(9)]);
        listing(&mut app, target, "/target", vec![]);
        let text = cells(&render(&mut app, 80, 24));
        assert!(
            text.contains("Esc上一步") && text.contains("F9预览同步"),
            "{text}"
        );
        key(&mut app, F(9));
        assert!(cells(&render(&mut app, 80, 24)).contains("Esc上一步"));
        app.take_requests();
        key(&mut app, Esc);
        assert!(matches!(
            app.take_requests().as_slice(),
            [Request::CancelPrepare]
        ));
        app.receive(Event::PrepareCancelled);
        assert!(cells(&render(&mut app, 80, 24)).contains("/target"));
        click(&mut app, Hit::Key(Esc));
        assert!(cells(&render(&mut app, 80, 24)).contains("/source"));
        key(&mut app, Esc);
        assert!(cells(&render(&mut app, 80, 24)).contains("新建单向同步规则"));
        key(&mut app, Esc);
        assert!(app.dialogs.is_empty() && app.take_requests().is_empty());
    }
}

#[test]
fn advanced_sync_fields_reuse_preview_and_invalidate_changed_scope() {
    let mut app = remote();
    keys(&mut app, &[Char('3'), Char('n'), Char('u')]);
    listing(&mut app, View::Local(String::new()), "/local", vec![]);
    key(&mut app, F(9));
    listing(&mut app, View::Directory("/".into()), "/", vec![]);
    key(&mut app, F(9));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if matches!(&d.op,Operation::Sync(r) if r.name=="local" && r.stable_for==60))
    );
    key(&mut app, Char('a'));
    for (w, h) in [(80, 24), (100, 30)] {
        let text = cells(&render(&mut app, w, h));
        assert!(
            text.contains("基本设置")
                && text.contains("运行计划")
                && text.contains("文件稳定性")
                && text.contains("排除规则")
                && text.contains("/local"),
            "{text}"
        );
    }
    assert!(cells(&render(&mut app, 80, 24)).contains("Esc上一步"));
    keys(&mut app, &[Right, Enter]);
    assert!(cells(&render(&mut app, 80, 24)).contains("Esc上一步"));
    for _ in 0..5 {
        key(&mut app, Backspace);
    }
    key(&mut app, Enter);
    assert!(app.message.contains("请输入规则名称"));
    app.input(Input::Paste("yudpic123".into()));
    keys(
        &mut app,
        &[
            Enter,
            Left,
            Down,
            Right,
            KeyCode::End,
            Enter,
            Backspace,
            Backspace,
            Char('0'),
            Enter,
        ],
    );
    assert!(app.message.contains("正整数"));
    keys(&mut app, &[Backspace, Char('7'), Enter]);
    assert!(app.take_requests().is_empty());
    keys(&mut app, &[Left, Down]);
    assert_row_spacing(
        &mut app,
        &["基本设置", "运行计划", "文件稳定性", "排除规则"],
    );
    assert_row_spacing(
        &mut app,
        &[
            "关闭",
            "10秒",
            "30秒",
            "✓60秒（推荐）",
            "2分钟",
            "5分钟",
            "10分钟",
            "自定义…",
        ],
    );
    for (width, height) in [(80, 24), (100, 30), (120, 36)] {
        let text = cells(&render(&mut app, width, height));
        let mut lines = text
            .lines()
            .skip_while(|line| !line.contains("在文件持续一段时间未变更后再同步，"));
        assert!(lines.next().is_some(), "{text}");
        assert!(
            lines
                .next()
                .is_some_and(|line| line.contains("以避免将正在写入中不完整的文件同步到云端。")),
            "{text}"
        );
        assert!(
            lines.nth(1).is_some_and(|line| line.contains("关闭")),
            "{text}"
        );
        assert!(text.contains("自定义…"), "{text}");
        if height >= 30 {
            for (menu, option) in [
                ("运行计划", "关闭"),
                ("文件稳定性", "10秒"),
                ("排除规则", "30秒"),
            ] {
                assert!(
                    text.lines()
                        .any(|line| line.contains(menu) && line.contains(option)),
                    "{text}"
                );
            }
        }
    }
    keys(
        &mut app,
        &[
            Right,
            KeyCode::End,
            Enter,
            Backspace,
            Backspace,
            Char('0'),
            Enter,
        ],
    );
    assert!(app.message.contains("正整数秒"));
    keys(&mut app, &[Backspace, Char('9'), Enter]);
    keys(
        &mut app,
        &[Left, Down, Right, KeyCode::End, Enter, Char('['), Enter],
    );
    assert!(app.message.contains("正则表达式无效"));
    key(&mut app, Backspace);
    app.input(Input::Paste("(?i)temp$".into()));
    key(&mut app, Enter);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::CancelPrepare]
    ));
    app.receive(Event::PrepareCancelled);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if matches!(&d.op,Operation::Sync(r) if r.name=="yudpic123" && r.interval_minutes==7 && r.stable_for==9 && r.excludes.contains(&"regex:(?i)temp$".into())))
    );
    app.receive(Event::Preview(Plan {
        id: "sync".into(),
        metrics: vec![],
        rows: vec![],
        offset: 0,
        summary: "空目录".into(),
        available: None,
    }));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("F9立即创建"), "{text}");
    key(&mut app, F(9));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Write{write:Write::CreateRule{interval_minutes:7,name,..},..}] if name=="yudpic123")
    );
}
