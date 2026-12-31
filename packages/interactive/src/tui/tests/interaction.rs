use super::*;
use crate::protocol::{Action, Filter, LoginStatus, Scope};
use KeyCode::{BackTab, Backspace, Char, Delete, Down, Enter, Esc, F, Left, Right, Tab, Up};
use crossterm::event::KeyEventKind;

fn keys(app: &mut App, codes: &[KeyCode]) {
    for &code in codes {
        key(app, code);
    }
}

fn scroll(app: &mut App, target: Hit, kind: MouseEventKind) {
    let area = app
        .hits
        .iter()
        .find(|(_, hit)| hit == &target)
        .expect("可滚动区域")
        .0;
    app.input(Input::Mouse(MouseEvent {
        kind,
        column: area.x,
        row: area.y,
        modifiers: KeyModifiers::NONE,
    }));
}

#[test]
fn mouse_wheel_navigation_and_toolbar_activation_do_not_change_selection() {
    let mut app = online(true);
    let id = app.files.id;
    page(&mut app, id, 1, vec![item(0), item(1)], false);
    app.take_requests();
    render(&mut app, 120, 36);
    scroll(&mut app, Hit::Row(0), MouseEventKind::ScrollDown);
    assert_eq!(app.files.cursor.index, 1);
    scroll(&mut app, Hit::Row(1), MouseEventKind::ScrollUp);
    assert_eq!(app.files.cursor.index, 0);
    scroll(&mut app, Hit::Nav(Page::Files), MouseEventKind::ScrollDown);
    assert!(app.nav && app.page == Page::Transfers);
    keys(&mut app, &[Down, Up, Up, Right]);
    assert!(!app.nav && app.page == Page::Files);
    keys(&mut app, &[Tab, Right, Left, Enter]);
    assert!(matches!(app.dialogs.last(), Some(Dialog::Files(_))));
    keys(&mut app, &[Left, Right, BackTab, Enter]);
    assert!(app.dialogs.is_empty() && app.share.is_none() && app.files.checked.is_empty());
    render(&mut app, 120, 36);
    click(&mut app, Hit::Check(1));
    assert!(app.files.checked.contains(&item(1).id));
    assert!(app.take_requests().is_empty());
}

#[test]
fn input_releases_repeats_and_small_terminal_do_not_submit() {
    let mut app = online(true);
    app.take_requests();
    for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
        app.input(Input::Key(KeyEvent::new_with_kind(
            Char('q'),
            KeyModifiers::NONE,
            kind,
        )));
    }
    assert!(app.quit.is_none());
    key(&mut app, Char('/'));
    app.input(Input::Paste("测试".into()));
    app.input(Input::Key(KeyEvent::new_with_kind(
        Enter,
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    )));
    assert!(matches!(app.dialogs.last(), Some(Dialog::Input { .. })));
    render(&mut app, 28, 8);
    assert!(app.small);
    keys(&mut app, &[Enter, Char('q'), Esc]);
    assert!(app.dialogs.is_empty() && app.quit.is_none() && app.take_requests().is_empty());
    app.receive(Event::Disconnected("断线".into()));
    key(&mut app, Char('q'));
    assert!(app.quit.is_some());
}

#[test]
fn settings_validate_limits_locally_and_only_submit_valid_changes() {
    for (symbol, limit) in [('+', 6), ('-', 4)] {
        let mut app = online(true);
        app.take_requests();
        keys(&mut app, &[Char('6'), Char(symbol)]);
        assert!(
            matches!(app.take_requests().as_slice(),[Request::Write{write:Write::SetLimit{limit:n,revision:1},..}] if *n==limit)
        );
    }
    let mut app = online(true);
    app.take_requests();
    keys(&mut app, &[Char('6'), Enter, Backspace, Char('0'), Enter]);
    assert!(app.message.contains("1–16") && app.take_requests().is_empty());
    keys(&mut app, &[Backspace, Char('1'), Char('6'), Enter]);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Write {
            write: Write::SetLimit { limit: 16, .. },
            ..
        }]
    ));
    let mut app = online(true);
    let (color, emoji) = (app.color, app.emoji);
    app.take_requests();
    keys(&mut app, &[Char('6'), Down, Down, Enter, Down, Enter]);
    assert_eq!((app.color, app.emoji), (!color, !emoji));
    keys(
        &mut app,
        &[KeyCode::End, Char('?'), Down, Up, Right, Left, Esc],
    );
    assert!(app.toolbar().iter().any(|(_, s)| s.contains("退出")));
    assert!(app.take_requests().is_empty());
}

#[test]
fn transfer_controls_distinguish_task_and_queue_and_confirm_clear() {
    for (status, action) in [
        (Status::Running, Action::Pause),
        (Status::Paused, Action::Resume),
    ] {
        for all in [false, true] {
            let mut app = online(true);
            let task = Task {
                op: Operation::Download,
                ..recovery::task(status)
            };
            snapshot(&mut app, 1, Account::Ready, vec![task]);
            app.take_requests();
            key(&mut app, Char('2'));
            assert!(app.toolbar().iter().any(|(k, _)| *k == Char('p')));
            key(&mut app, if all { Char('p') } else { Char(' ') });
            let requests = app.take_requests();
            let [
                Request::Write {
                    write:
                        Write::Control {
                            scope,
                            action: sent,
                            revision,
                        },
                    ..
                },
            ] = requests.as_slice()
            else {
                panic!("预期单次控制请求")
            };
            assert_eq!(*revision, if all { 1 } else { 7 });
            assert!(matches!(
                (sent, &action),
                (Action::Pause, Action::Pause) | (Action::Resume, Action::Resume)
            ));
            assert!(if all {
                matches!(scope, Scope::All)
            } else {
                matches!(scope,Scope::Task(id) if id=="task")
            });
        }
    }
    let mut app = online(true);
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Done)],
    );
    app.take_requests();
    keys(&mut app, &[Char('2'), Char(' '), Char('c')]);
    assert!(cells(&render(&mut app, 80, 24)).contains("清除已完成记录"));
    key(&mut app, Esc);
    assert!(app.take_requests().is_empty());
    keys(&mut app, &[Char('c'), Right, Enter]);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Write {
            write: Write::Control {
                scope: Scope::All,
                action: Action::Clear,
                ..
            },
            ..
        }]
    ));
}

#[test]
fn filter_resets_on_escape_while_page_is_loading() {
    let mut app = online(true);
    app.take_requests();
    keys(&mut app, &[Char('2'), Char('f')]);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Tasks(q)] if q.filter != Filter::All)
    );
    key(&mut app, Esc);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Tasks(q)] if q.rule.is_none() && q.filter==Filter::All && q.page==0)
    );
    let mut app = online(true);
    key(&mut app, Char('2'));
    app.take_requests();
    app.totals.query.page = 2;
    app.totals.more = true;
    for k in ['[', ']'] {
        assert!(!app.toolbar().iter().any(|(code, _)| *code == Char(k)));
    }
    keys(&mut app, &[Char('?'), Esc, KeyCode::Home, KeyCode::Home]);
    assert!(matches!(app.take_requests().as_slice(),[Request::Tasks(q)] if q.page==1));
}

#[test]
fn trash_paging_and_restore_use_only_the_selection_in_the_original_list() {
    let mut app = online(true);
    app.take_requests();
    key(&mut app, Char('4'));
    let id = app.trash.id;
    app.take_requests();
    app.receive(Event::PageError {
        view: id,
        message: "读取失败".into(),
    });
    key(&mut app, Enter);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Browse{view,page:1,..}] if *view==id)
    );
    page(&mut app, id, 1, vec![item(0), item(1)], true);
    keys(&mut app, &[Char('?'), Esc, KeyCode::End]);
    assert!(!app.toolbar().iter().any(|(_, s)| s.contains("加载更多")));
    render(&mut app, 100, 30);
    click(&mut app, Hit::Row(2));
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Browse { page: 2, .. }]
    ));
    page(&mut app, id, 2, vec![item(2)], false);
    keys(&mut app, &[KeyCode::Home, Char(' '), Down, Char(' ')]);
    assert_eq!(app.trash.checked.len(), 2);
    assert!(app.toolbar().iter().any(|(code, _)| *code == Delete));
    keys(&mut app, &[Esc, Char(' '), Char('r')]);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if d.op==Operation::Restore && d.sources==[item(1)])
    );
}

#[test]
fn initial_login_help_switches_modes_and_validates_manual_entry() {
    let mut app = App::new(false);
    app.receive(connected(false, env!("CARGO_PKG_VERSION")));
    snapshot(&mut app, 1, Account::Missing, vec![]);
    app.take_requests();
    key(&mut app, Char('?'));
    let text = cells(&render(&mut app, 100, 32));
    assert!(text.contains("刷新二维码") && text.contains("Token登录"));
    keys(&mut app, &[Esc, Tab, BackTab, F(8), F(9)]);
    assert!(matches!(app.dialogs.last(),Some(Dialog::Login(l)) if l.message.contains("请输入")));
    app.take_requests();
    keys(
        &mut app,
        &[
            Char('a'),
            Char('b'),
            Left,
            Right,
            Backspace,
            Char('c'),
            Enter,
        ],
    );
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Login{token:Some(t),..}] if t.0=="ac")
    );
    keys(&mut app, &[Enter, Char('x'), Esc]);
    app.take_requests();
    key(&mut app, F(8));
    assert!(matches!(app.dialogs.last(),Some(Dialog::Login(l)) if l.token.as_deref()==Some("")));
    keys(&mut app, &[Tab, Enter, Char('r')]);
    let requests = app.take_requests();
    let [Request::Login { id, token: None }] = requests.as_slice() else {
        panic!("应重新扫码")
    };
    app.receive(Event::Login {
        id: *id,
        status: LoginStatus::Qr("x".repeat(5000)),
    });
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::LoginCancel]
    ));
    assert!(cells(&render(&mut app, 100, 32)).contains("无法显示二维码"));
}

#[test]
fn transfer_sources_share_status_groups_and_scope_toolbar_actions() {
    let mut app = online(true);
    let manual = Task {
        op: Operation::Download,
        name: "手动.txt".into(),
        ..recovery::task(Status::Done)
    };
    let synced = Task {
        op: Operation::Upload,
        id: "sync".into(),
        rule: Some("rule".into()),
        name: "同步文件.txt".into(),
        ..recovery::task(Status::Done)
    };
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![manual.clone(), synced.clone()],
    );
    app.take_requests();
    key(&mut app, Char('2'));
    for (w, h) in [(80, 24), (100, 30)] {
        let text = cells(&render(&mut app, w, h));
        assert!(
            text.contains("已完成2")
                && text.contains("⬇\u{fe0e}手动.txt")
                && text.contains("⬆\u{fe0e}[同步]同步文件.txt"),
            "{text}"
        );
    }
    for (filter, label) in [
        (Filter::Manual, "手动传输"),
        (Filter::Upload, "手动上传"),
        (Filter::Download, "手动下载"),
        (Filter::Sync, "同步传输"),
    ] {
        key(&mut app, Char('f'));
        assert!(
            matches!(app.take_requests().as_slice(),[Request::Tasks(query)] if query.filter==filter)
        );
        snapshot(
            &mut app,
            1,
            Account::Ready,
            vec![manual.clone(), synced.clone()],
        );
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.contains(&format!("筛选：{label}")), "{text}");
        assert_eq!(
            text.contains("手动.txt"),
            matches!(filter, Filter::Manual | Filter::Download)
        );
        assert_eq!(text.contains("[同步]同步文件.txt"), filter == Filter::Sync);
    }
    app.totals.has_paused = true;
    app.totals.running = 5;
    app.take_requests();
    key(&mut app, Char('p'));
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Write {
            write: Write::Control {
                scope: Scope::Filtered(Filter::Sync),
                action: Action::Resume,
                ..
            },
            ..
        }]
    ));
    for (code, expected) in [(Char('x'), Action::Cancel), (Char('c'), Action::Clear)] {
        key(&mut app, code);
        assert!(cells(&render(&mut app, 80, 24)).contains("「同步传输」"));
        key(&mut app, Esc);
        assert!(app.take_requests().is_empty());
        keys(&mut app, &[code, Char('y')]);
        let requests = app.take_requests();
        assert!(
            matches!(requests.as_slice(),[Request::Write{write:Write::Control{scope:Scope::Filtered(Filter::Sync), action,..},..}] if *action==expected)
        );
        acknowledge(&mut app, &requests);
    }
    app.rule_scope = Some("rule".into());
    assert!(!cells(&render(&mut app, 80, 24)).contains("[同步]"));
}

#[test]
fn scrolling_to_more_ignores_clicks_on_the_previous_panel_before_redraw() {
    let mut app = online(true);
    app.take_requests();
    key(&mut app, Char('6'));
    render(&mut app, 120, 36);
    let row = super::layout::hit(&app, Hit::Row(0));
    scroll(&mut app, Hit::Nav(Page::Settings), MouseEventKind::ScrollUp);
    assert_eq!(app.page, Page::More);
    app.input(Input::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: row.x,
        row: row.y,
        modifiers: KeyModifiers::NONE,
    }));
    assert!(app.nav && app.dialogs.is_empty() && app.take_requests().is_empty());
    key(&mut app, Enter);
    assert!(!app.nav && app.page == Page::More && app.take_requests().is_empty());
    key(&mut app, Enter);
    assert_eq!(app.page, Page::Shares);
    assert_eq!(app.take_requests().len(), 1);
    render(&mut app, 120, 36);
    scroll(&mut app, Hit::Nav(Page::More), MouseEventKind::ScrollDown);
    assert_eq!(app.page, Page::Settings);
    scroll(&mut app, Hit::Nav(Page::Settings), MouseEventKind::ScrollUp);
    assert_eq!(app.page, Page::More);
    assert!(app.share.is_none() && app.take_requests().is_empty());
}
