use super::*;
use crossterm::event::KeyCode::{Char, Enter, Esc, F};

fn rename_form(items: Vec<Item>) -> App {
    let mut app = online(true);
    let view = app.files.id;
    page(&mut app, view, 1, items, false);
    app.take_requests();
    key(&mut app, Char(' '));
    key(&mut app, F(10));
    key(&mut app, F(2));
    assert!(matches!(app.dialogs.last(), Some(Dialog::Input { .. })));
    app
}

fn replace_name(app: &mut App, name: &str) {
    app.input(Input::Key(KeyEvent::new(Char('u'), KeyModifiers::CONTROL)));
    app.input(Input::Paste(name.into()));
}

#[test]
fn save_queues_one_rename_and_only_completion_refreshes_the_selection() {
    for submit in [Enter, F(9)] {
        let mut app = rename_form(vec![item(1)]);
        replace_name(&mut app, "新名称.txt");
        key(&mut app, submit);
        assert!(cells(&render(&mut app, 80, 24)).contains("正在提交"));
        let requests = app.take_requests();
        let [
            Request::Write {
                id,
                write: Write::Rename { source, name },
            },
        ] = requests.as_slice()
        else {
            panic!("保存应直接提交一次重命名");
        };
        assert_eq!(source, &item(1));
        assert_eq!(name, "新名称.txt");
        app.receive(Event::Receipt {
            background: None,
            accepted: Some(true),
            id: id.clone(),
            message: "已接收".into(),
        });
        assert!(app.dialogs.is_empty());
        let mut task = Task {
            op: Operation::Rename,
            source: source.path.clone(),
            target: format!("/{name}"),
            ..recovery::task(Status::Running)
        };
        snapshot(&mut app, 1, Account::Ready, vec![task.clone()]);
        assert!(app.take_requests().is_empty());
        assert_eq!(app.files.items, [item(1)]);

        task.status = Status::Done;
        snapshot(&mut app, 1, Account::Ready, vec![task.clone()]);
        let view = app.files.id;
        assert!(
            matches!(app.take_requests().as_slice(), [Request::Browse { view: id, page: 1, .. }, Request::Quota] if *id == view)
        );
        let renamed = Item {
            name: name.clone(),
            path: task.target.clone(),
            ..item(1)
        };
        page(&mut app, view, 1, vec![item(2), renamed], false);
        assert_eq!(app.files.cursor.index, 1);
        assert!(app.files.checked.contains("file-1"));
        snapshot(&mut app, 1, Account::Ready, vec![task]);
        assert!(app.take_requests().is_empty());
    }
}

#[test]
fn invalid_unchanged_or_cancelled_rename_does_not_submit() {
    let mut app = rename_form(vec![item(1)]);
    key(&mut app, Enter);
    assert!(app.notice.as_ref().unwrap().text.contains("名称相同"));
    assert!(app.take_requests().is_empty());

    let mut app = rename_form(vec![item(1)]);
    replace_name(&mut app, "../新名称");
    key(&mut app, Enter);
    assert!(matches!(app.dialogs.last(), Some(Dialog::Input { .. })));
    key(&mut app, Esc);
    assert!(app.take_requests().is_empty());
}

fn preview(target: &str, decision: Decision, choices: Vec<Decision>) -> Event {
    Event::Preview(Plan {
        id: "rename".into(),
        rows: vec![PlanRow {
            source: item(1),
            target: target.into(),
            note: String::new(),
            decision,
            choices,
        }],
        metrics: vec![],
        available: None,
        offset: 0,
        summary: String::new(),
    })
}

#[test]
fn search_rename_only_commits_the_resolved_selection_and_requested_target() {
    for target in ["/新名称", "/其他名称"] {
        let mut app = rename_form(vec![Item {
            id: "search:1:1:0".into(),
            ..item(1)
        }]);
        replace_name(&mut app, "新名称");
        key(&mut app, Enter);
        assert!(matches!(
            app.take_requests().as_slice(),
            [Request::Prepare(_)]
        ));
        app.receive(preview(
            target,
            Decision::Apply,
            vec![Decision::Apply, Decision::Skip],
        ));
        let requests = app.take_requests();
        if target == "/新名称" {
            acknowledge(&mut app, &requests);
            assert!(app.dialogs.is_empty());
            assert!(
                matches!(requests.as_slice(), [Request::Write { write: Write::Commit { plan, decisions }, .. }] if plan == "rename" && decisions == &[Decision::Apply])
            );
        } else {
            assert!(matches!(app.dialogs.last(), Some(Dialog::Input { .. })));
            assert!(matches!(requests.as_slice(), [Request::Discard(id)] if id == "rename"));
        }
    }
}

#[test]
fn existing_name_still_requires_a_conflict_decision() {
    let mut app = rename_form(vec![item(1), item(2)]);
    replace_name(&mut app, &item(2).name);
    key(&mut app, Enter);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Prepare(_)]
    ));
    app.receive(preview(
        &item(2).path,
        Decision::Skip,
        vec![Decision::Skip, Decision::KeepBoth],
    ));
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Review { button: 0, .. })
    ));
    assert!(cells(&render(&mut app, 80, 24)).contains("重命名冲突"));
    key(&mut app, Enter);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Discard(_)]
    ));
}
