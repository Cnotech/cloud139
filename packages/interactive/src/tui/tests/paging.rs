use super::*;
use crate::protocol::{Action, Filter, PLAN_PAGE, PlanMetric};

#[test]
fn removal_pages_keep_the_selected_scope_and_submit_all_items() {
    let mut app = online(true);
    app.take_requests();
    app.receive(Event::Page {
        view: app.files.id,
        path: "/".into(),
        page: 1,
        items: vec![item(1)],
        more: false,
        total: Some(1),
    });
    key(&mut app, KeyCode::Delete);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Prepare(_)]
    ));
    let row = PlanRow {
        source: item(1),
        target: "/a".into(),
        note: "操作".into(),
        decision: Decision::Apply,
        choices: vec![Decision::Apply, Decision::Skip],
    };
    app.receive(Event::Preview(Plan {
        id: "p".into(),
        summary: "预览".into(),
        rows: vec![row.clone(); PLAN_PAGE],
        metrics: vec![
            PlanMetric {
                decision: Decision::Apply,
                parent: None,
                size: Some(1),
                kind: crate::protocol::PlanKind::File,
                conflict: false
            };
            PLAN_PAGE + 1
        ],
        available: None,
        offset: 0,
    }));
    let first = cells(&render(&mut app, 80, 24));
    assert!(first.contains("确认全部") && !first.contains("Space"));
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::End);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::PreviewPage {
            offset: PLAN_PAGE,
            ..
        }]
    ));
    let screen = cells(&render(&mut app, 80, 24));
    assert!(
        screen.contains("正在加载更多") && !screen.contains("确认全部"),
        "{screen}"
    );
    for code in [']', ' ', 'y'] {
        key(&mut app, KeyCode::Char(code));
    }
    assert!(!app.hits.iter().any(|(_, hit)| *hit == Hit::DialogButton(1)));
    assert!(app.take_requests().is_empty());
    app.receive(Event::PreviewPage {
        plan: "old".into(),
        offset: PLAN_PAGE,
        rows: vec![],
    });
    assert!(cells(&render(&mut app, 80, 24)).contains("正在加载更多"));
    app.receive(Event::PreviewPage {
        plan: "p".into(),
        offset: PLAN_PAGE,
        rows: vec![row],
    });
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Write{write:Write::Commit{decisions,..},..}]
        if decisions.len() == PLAN_PAGE + 1 && decisions.iter().all(|d| *d == Decision::Apply))
    );
}

#[test]
fn hidden_filter_and_exit_use_queue_wide_totals() {
    let mut app = online(true);
    app.take_requests();
    app.totals.more = true;
    app.totals.waiting = 300;
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::End);
    assert!(matches!(app.take_requests().as_slice(),[Request::Tasks(q)] if q.page==1));
    for _ in 0..6 {
        key(&mut app, KeyCode::Char('f'));
    }
    assert!(
        matches!(app.take_requests().last(),Some(Request::Tasks(q)) if q.filter==Filter::Hidden && q.page==0)
    );
    key(&mut app, KeyCode::Char('q'));
    assert!(app.quit.is_none());
    assert!(cells(&render(&mut app, 100, 30)).contains("排队300项"));
    key(&mut app, KeyCode::Esc);
    let mut task = super::recovery::task(Status::Unknown);
    task.evidence.hidden = true;
    snapshot(&mut app, 1, Account::Ready, vec![task]);
    key(&mut app, KeyCode::Enter);
    render(&mut app, 100, 30);
    click(&mut app, Hit::DialogButton(3));
    key(&mut app, KeyCode::Enter);
    assert!(app.take_requests().is_empty());
    render(&mut app, 100, 30);
    click(&mut app, Hit::DialogButton(3));
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Write {
            write: Write::Control {
                action: Action::Release,
                ..
            },
            ..
        }]
    ));
}

#[test]
fn summary_tracks_merged_parents_conflicts_and_edited_bytes() {
    use crate::protocol::PlanKind;
    let mut app = online(true);
    let mut folder = item(1);
    folder.dir = true;
    let row = |source: Item, decision: Decision, choices: Vec<Decision>| PlanRow {
        source,
        target: "/target".into(),
        note: String::new(),
        decision,
        choices,
    };
    let rows = vec![
        row(
            folder,
            Decision::Apply,
            vec![Decision::Apply, Decision::Skip],
        ),
        row(
            item(2),
            Decision::Skip,
            vec![Decision::Skip, Decision::Overwrite],
        ),
        row(
            item(3),
            Decision::Apply,
            vec![Decision::Apply, Decision::Skip],
        ),
    ];
    let metrics: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| PlanMetric {
            decision: row.decision.clone(),
            parent: (i != 0).then_some(0),
            kind: if i == 0 {
                PlanKind::Merge
            } else {
                PlanKind::File
            },
            size: Some(4),
            conflict: i == 1,
        })
        .collect();
    app.dialogs.push(Dialog::Review {
        draft: Draft {
            op: Operation::Download,
            sources: vec![],
            target: "/target".into(),
        },
        decisions: metrics.iter().map(|m| m.decision.clone()).collect(),
        plan: Plan {
            id: "p".into(),
            summary: String::new(),
            metrics,
            rows,
            offset: 0,
            available: Some(99),
        },
        conflict_task: None,
        summary: None,
        loading: None,
        cursor: Default::default(),
        button: 0,
    });
    let text = cells(&render(&mut app, 100, 30));
    assert!(
        text.contains("下载1项·预计4B·冲突1")
            && text.contains("可用99B")
            && text.contains("Space切换冲突处理")
            && text.contains("同名跳过"),
        "{text}"
    );
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let text = cells(&render(&mut app, 100, 30));
    assert!(text.contains("下载2项·预计8B·替换1") && text.contains("y确认替换"));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    assert!(cells(&render(&mut app, 100, 30)).contains("下载2项·预计8B·替换1"));
    click(&mut app, Hit::PlanRow(2));
    click(&mut app, Hit::PlanRow(2));
    assert!(cells(&render(&mut app, 100, 30)).contains("下载2项·预计8B·替换1"));
    click(&mut app, Hit::PlanRow(1));
    click(&mut app, Hit::PlanRow(1));
    assert!(cells(&render(&mut app, 100, 30)).contains("下载1项·预计4B·冲突1"));
}

#[test]
fn retry_stays_in_child_and_discards_stale_errors() {
    let mut app = online(true);
    let root = app.files.id;
    let child = Item {
        dir: true,
        id: "folder-id".into(),
        path: "/114".into(),
        name: "114".into(),
        ..Default::default()
    };
    page(&mut app, root, 1, vec![child], false);
    app.take_requests();
    for attempt in 0..3 {
        key(&mut app, KeyCode::Enter);
        let view = app.files.id;
        let check = |app: &mut App| {
            assert!(matches!(app.take_requests().as_slice(),
                [Request::Browse {view: v, query: View::Directory(path), directory_id: Some(id), page: 1, ..}]
                    if *v == view && id == "folder-id" && path == "/114"));
        };
        check(&mut app);
        let failure = Event::PageError {
            view,
            message: "网络请求超时".into(),
        };
        app.receive(failure.clone());
        let screen = cells(&render(&mut app, 100, 30));
        assert!(screen.contains("重试") && !screen.contains("Enter") && !screen.contains("退格"));
        assert!(!screen.contains("/114·0项") && !screen.contains("已加载0/0"));
        match attempt {
            0 => key(&mut app, KeyCode::Esc),
            1 => click(&mut app, Hit::Row(0)),
            _ => {
                key(&mut app, KeyCode::Enter);
                key(&mut app, KeyCode::Enter);
                check(&mut app);
                page(&mut app, view, 1, vec![item(1)], false);
                assert_eq!(app.files.id, view);
            }
        }
        app.receive(failure);
        if attempt != 2 {
            assert_eq!(app.files.id, root);
        }
        assert!(!cells(&render(&mut app, 100, 30)).contains("网络请求超时"));
    }
}

#[test]
fn unsent_browse_error_clears_when_retrying_an_empty_directory() {
    let mut app = online(true);
    let root = app.files.id;
    let request = app.take_requests().remove(0);
    app.send_failed(request);
    assert!(cells(&render(&mut app, 100, 30)).contains("请求暂未发送"));
    key(&mut app, KeyCode::Enter);
    assert!(!cells(&render(&mut app, 100, 30)).contains("请求暂未发送"));
    page(&mut app, root, 1, vec![], false);
    let screen = cells(&render(&mut app, 100, 30));
    assert!(screen.contains("目录为空") && screen.contains("·0项"));
}

#[test]
fn cloud_picker_uses_directory_id_and_manual_location_drops_it() {
    let mut app = online(true);
    let root = app.files.id;
    page(&mut app, root, 1, vec![item(1)], false);
    app.take_requests();
    key(&mut app, KeyCode::Char('c'));
    let requests = app.take_requests();
    let [Request::Browse { view, .. }] = requests.as_slice() else {
        panic!("应打开云端目录选择器")
    };
    page(
        &mut app,
        *view,
        1,
        vec![Item {
            dir: true,
            path: "/项目".into(),
            name: "项目".into(),
            id: "project".into(),
            ..Default::default()
        }],
        false,
    );
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.take_requests().as_slice(),
        [Request::Browse{directory_id:Some(id),query:View::Directory(path),..}] if id=="project" && path=="/项目"));
    key(&mut app, KeyCode::Char('e'));
    app.input(Input::Paste("/其他".into()));
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.take_requests().as_slice(),
        [Request::Browse{directory_id:None,query:View::Directory(path),..}] if path=="/其他"));
}

#[test]
fn stale_transfer_snapshots_do_not_end_filter_loading_or_enable_old_rows() {
    let mut app = online(true);
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Running)],
    );
    app.totals.more = true;
    app.take_requests();
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::End);
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char(' '));
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("正在加载更多") && text.contains("工程目录"),
        "{text}"
    );
    assert_eq!(app.take_requests().len(), 1);
    for _ in 0..2 {
        key(&mut app, KeyCode::Char('f'));
    }
    for request in app.take_requests() {
        let Request::Tasks(query) = request else {
            panic!()
        };
        let latest = query.filter == Filter::Download;
        let totals = crate::protocol::Totals {
            query,
            ..Default::default()
        };
        app.receive(Event::Snapshot {
            epoch: 1,
            account: Account::Ready,
            username: None,
            state: State {
                totals,
                revision: 1,
                limit: 5,
                tasks: vec![],
                rules: vec![],
            },
        });
        let text = cells(&render(&mut app, 80, 24));
        assert_eq!(text.contains("正在加载"), !latest, "{text}");
        assert_eq!(text.contains("暂无传输任务"), latest);
    }
}
