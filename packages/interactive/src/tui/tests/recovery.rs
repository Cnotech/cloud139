use super::*;
use crate::protocol::{Action, Scope};

pub(super) fn task(status: Status) -> Task {
    Task {
        evidence: Default::default(),
        op: Operation::Remove,
        id: "task".into(),
        job: "job".into(),
        rule: None,
        name: "工程目录".into(),
        source: "/工程目录".into(),
        target: "/旧工程目录".into(),
        status,
        bytes: 0,
        total: None,
        detail: "写入结果待核实".into(),
        revision: 7,
    }
}

#[test]
fn pending_task_actions_use_current_item_and_never_repeat_original_write() {
    let mut app = online(true);
    snapshot(&mut app, 1, Account::Ready, vec![task(Status::Unknown)]);
    app.take_requests();
    key(&mut app, KeyCode::Char('2'));
    assert!(
        !app.toolbar()
            .iter()
            .any(|(key, _)| *key == KeyCode::Char('c'))
    );
    key(&mut app, KeyCode::Enter);
    let terminal = render(&mut app, 80, 24);
    let visible = cells(&terminal);
    assert!(visible.contains("结果尚未确认"));
    assert!(visible.contains("写入结果待核实"));

    click(&mut app, Hit::DialogButton(1));
    let terminal = render(&mut app, 80, 24);
    assert!(cells(&terminal).contains("/旧工程目录"));
    assert!(app.take_requests().is_empty());
    key(&mut app, KeyCode::Esc);
    let terminal = render(&mut app, 80, 24);
    assert!(cells(&terminal).contains("任务详情"));

    click(&mut app, Hit::DialogButton(2));
    let requests = app.take_requests();
    assert!(matches!(requests.as_slice(),
        [Request::Write { write: Write::Control { scope: Scope::Task(id), action: Action::Recheck, revision: 7 }, .. }]
        if id == "task"
    ));
    acknowledge(&mut app, &requests);

    key(&mut app, KeyCode::Enter);
    render(&mut app, 80, 24);
    click(&mut app, Hit::DialogButton(3));
    key(&mut app, KeyCode::Enter);
    assert!(app.take_requests().is_empty());
    assert!(matches!(app.dialogs.last(), Some(Dialog::Text { title, .. }) if title == "任务详情"));
    render(&mut app, 80, 24);
    click(&mut app, Hit::DialogButton(3));
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    assert!(matches!(requests.as_slice(),
        [Request::Write { write: Write::Control { scope: Scope::Task(id), action: Action::Forget, revision: 7 }, .. }]
        if id == "task"
    ));
    acknowledge(&mut app, &requests);
    assert!(app.dialogs.is_empty());
}

#[test]
fn folder_removal_confirms_scope_and_invalidates_older_views_after_completion() {
    let mut app = online(true);
    let root = app.files.id;
    let folder = Item {
        id: "dir".into(),
        name: "工程目录".into(),
        path: "/工程目录".into(),
        dir: true,
        ..Item::default()
    };
    page(&mut app, root, 1, vec![folder.clone(), item(1)], false);
    app.take_requests();

    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Delete);
    let requests = app.take_requests();
    assert!(
        matches!(requests.as_slice(), [Request::Prepare(Draft { op: Operation::Remove, sources, .. })] if sources == std::slice::from_ref(&folder))
    );
    app.receive(Event::Preview(Plan {
        metrics: vec![],
        available: None,
        offset: 0,
        id: "remove".into(),
        summary: "确认范围 1 项".into(),
        rows: vec![PlanRow {
            source: folder.clone(),
            target: folder.path.clone(),
            note: String::new(),
            decision: Decision::Apply,
            choices: vec![Decision::Apply],
        }],
    }));
    let terminal = render(&mut app, 80, 24);
    assert!(cells(&terminal).contains("将移入1个目录及其子项"));
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.take_requests().as_slice(), [Request::Discard(id)] if id == "remove"));

    key(&mut app, KeyCode::Enter);
    let child = app.files.id;
    app.take_requests();
    page(&mut app, child, 1, Vec::new(), false);
    snapshot(&mut app, 1, Account::Ready, vec![task(Status::Done)]);
    assert!(
        matches!(app.take_requests().as_slice(), [Request::Browse { query: View::Directory(path), page: 1, .. }, Request::Quota] if path == "/工程目录")
    );
    key(&mut app, KeyCode::Backspace);
    let refreshed = app.files.id;
    assert_ne!(root, refreshed);
    assert!(app.files.stale);
    assert!(
        matches!(app.take_requests().as_slice(), [Request::Browse { view, query: View::Directory(path), page: 1, directory_id: None, .. }] if *view == refreshed && path == "/")
    );
    page(&mut app, refreshed, 1, vec![item(1)], false);
    assert!(!app.files.stale);
    assert!(app.files.checked.is_empty());
    assert_eq!(app.files.items, vec![item(1)]);
}

#[test]
fn queue_toolbar_controls_all_and_waiting_menu_reorders_only_selected_item() {
    let mut app = online(true);
    let waiting = task(Status::Waiting);
    snapshot(&mut app, 1, Account::Ready, vec![waiting]);
    app.take_requests();
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Char('x'));
    key(&mut app, KeyCode::Enter);
    assert!(app.take_requests().is_empty());

    key(&mut app, KeyCode::Char('x'));
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    assert!(matches!(
        requests.as_slice(),
        [Request::Write {
            write: Write::Control {
                scope: Scope::All,
                action: Action::Cancel,
                ..
            },
            ..
        }]
    ));
    acknowledge(&mut app, &requests);

    key(&mut app, KeyCode::Enter);
    render(&mut app, 80, 24);
    click(&mut app, Hit::DialogButton(1));
    let terminal = render(&mut app, 80, 24);
    assert!(cells(&terminal).contains("提前u"));
    click(&mut app, Hit::DialogButton(0));
    assert!(matches!(app.take_requests().as_slice(),
        [Request::Write { write: Write::Control { scope: Scope::Task(id), action: Action::Up, .. }, .. }]
        if id == "task"
    ));
}

#[test]
fn unknown_target_displays_only_available_location_evidence() {
    let mut app = online(true);
    let mut unresolved = task(Status::Unknown);
    unresolved.target.clear();
    snapshot(&mut app, 1, Account::Ready, vec![unresolved]);
    app.take_requests();
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Enter);
    render(&mut app, 80, 24);
    click(&mut app, Hit::DialogButton(1));
    let terminal = render(&mut app, 80, 24);
    assert!(cells(&terminal).contains("实际落点尚未确认"));
    assert!(!cells(&terminal).contains("复制路径"));
    assert!(app.take_requests().is_empty());
}

#[test]
fn damaged_records_offer_backup_first_and_confirm_exit() {
    use crate::store::InvalidRecord;
    for reason in [InvalidRecord::TASK, InvalidRecord::RULE] {
        let mut app = online(true);
        app.emoji = true;
        snapshot(&mut app, 1, Account::Invalid(reason.to_string()), vec![]);
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.contains(reason.0), "{text}");
        assert!(text.contains("💡提示退出后先保留原库"));
        assert_eq!(text.matches("cloud139clean").count(), 1);
        assert!(text.contains("所有实例"));
        assert!(!text.contains("配置无法读取"));
        key(&mut app, KeyCode::Char('q'));
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.contains("无法读取任务状态"), "{text}");
        key(&mut app, KeyCode::Esc);
        assert!(app.quit.is_none());
        assert!(cells(&render(&mut app, 80, 24)).contains("cloud139clean"));
    }
}

#[test]
fn only_unreadable_evidence_suggests_cleanup_in_task_details() {
    for local in [true, false] {
        for damaged in [true, false] {
            let mut app = online(local);
            app.emoji = true;
            let mut entry = task(Status::Unknown);
            if damaged {
                entry.detail = crate::store::InvalidRecord::EVIDENCE.to_string();
            }
            snapshot(&mut app, 1, Account::Ready, vec![entry]);
            key(&mut app, KeyCode::Char('2'));
            key(&mut app, KeyCode::Enter);
            let text = cells(&render(&mut app, 80, 24));
            assert_eq!(text.contains("cloud139clean"), damaged, "{text}");
            assert_eq!(text.contains("先核实结果并备份"), damaged, "{text}");
            assert_eq!(text.contains("在服务主机"), damaged && !local, "{text}");
        }
    }
}

#[test]
fn background_evidence_recovery_hint_is_shown_once() {
    use crate::{protocol::Background, store::InvalidRecord};
    let mut app = online(false);
    app.emoji = true;
    app.totals.background.push(Background {
        job: "job".into(),
        op: Operation::Remove,
        total: 2,
        done: 0,
        pending: 0,
        running: 0,
        checking: 0,
        unknown: 2,
        skipped: 0,
        label: "资料".into(),
        offset: Some(0),
        objects: vec![],
        issues: (1..=2)
            .map(|i| format!("{i}. 资料 · 结果未确认  {}", InvalidRecord::EVIDENCE))
            .collect(),
    });
    key(&mut app, KeyCode::F(8));
    key(&mut app, KeyCode::Enter);
    let text = cells(&render(&mut app, 80, 24));
    assert_eq!(text.matches("cloud139clean").count(), 1, "{text}");
    assert!(text.contains("💡先核实结果并备份"));
    assert!(text.contains("在服务主机"));
}
