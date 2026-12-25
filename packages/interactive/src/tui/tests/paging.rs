use super::*;
use crate::protocol::{Action, Filter, PLAN_PAGE, PlanMetric};

#[test]
fn preview_pages_keep_edits_and_submit_complete_decisions() {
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
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Char(']'));
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::PreviewPage {
            offset: PLAN_PAGE,
            ..
        }]
    ));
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
        if decisions.len()==PLAN_PAGE+1 && decisions[0]==Decision::Skip && decisions[1]==Decision::Apply && decisions[PLAN_PAGE]==Decision::Skip)
    );
}

#[test]
fn hidden_filter_and_exit_use_queue_wide_totals() {
    let mut app = online(true);
    app.take_requests();
    app.totals.more = true;
    app.totals.waiting = 300;
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Char(']'));
    assert!(matches!(app.take_requests().as_slice(),[Request::Tasks(q)] if q.page==1));
    for _ in 0..6 {
        key(&mut app, KeyCode::Char('f'));
    }
    assert!(
        matches!(app.take_requests().last(),Some(Request::Tasks(q)) if q.filter==Filter::Hidden && q.page==0)
    );
    key(&mut app, KeyCode::Char('q'));
    assert!(!app.quit);
    assert!(cells(&render(&mut app, 100, 30)).contains("排队300项"));
    key(&mut app, KeyCode::Esc);
    let mut task = super::recovery::task(Status::Unknown);
    task.evidence.hidden = true;
    app.tasks.push(task);
    key(&mut app, KeyCode::Enter);
    render(&mut app, 100, 30);
    click(&mut app, Hit::DialogButton(4));
    key(&mut app, KeyCode::Enter);
    assert!(app.take_requests().is_empty());
    render(&mut app, 100, 30);
    click(&mut app, Hit::DialogButton(4));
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
        retargetable: false,
        summary: None,
        cursor: Default::default(),
        button: 0,
    });
    let text = cells(&render(&mut app, 100, 30));
    assert!(
        text.contains("新增1·替换0·跳过0·冲突1·预计4B") && text.contains("可用99B"),
        "{text}"
    );
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(cells(&render(&mut app, 100, 30)).contains("新增1·替换1·跳过0·冲突0·预计8B"));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    assert!(cells(&render(&mut app, 100, 30)).contains("新增0·替换0·跳过3·冲突0·预计0B"));
}
