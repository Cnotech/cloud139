use super::*;
use crate::protocol::{Background, Totals};
use KeyCode::{Char, Delete, Down, Enter, Esc, F, PageDown, PageUp, Tab};

fn record(job: &str, op: Operation) -> Background {
    Background {
        job: job.into(),
        op,
        total: 2,
        done: 2,
        pending: 0,
        running: 0,
        checking: 0,
        unknown: 0,
        skipped: 0,
        label: job.into(),
        offset: None,
        objects: vec![],
        issues: vec![],
    }
}

fn update(app: &mut App, records: Vec<Background>) {
    app.receive(Event::Snapshot {
        epoch: 1,
        account: Account::Ready,
        username: None,
        state: State {
            totals: Totals {
                background: records,
                ..Default::default()
            },
            limit: 5,
            revision: 1,
            tasks: vec![],
            rules: vec![],
        },
    });
}

fn open(records: Vec<Background>) -> App {
    let mut app = online(true);
    update(&mut app, records);
    app.take_requests();
    key(&mut app, F(8));
    app
}

#[test]
fn activity_list_displays_distinct_states_and_keeps_focus_by_job_after_expiry() {
    let records = vec![
        record("a", Operation::Mkdir),
        Background {
            done: 1,
            ..record("b", Operation::Move)
        },
        Background {
            done: 0,
            ..record("c", Operation::Remove)
        },
        Background {
            done: 0,
            skipped: 2,
            ..record("d", Operation::Restore)
        },
        Background {
            done: 0,
            pending: 2,
            checking: 1,
            ..record("e", Operation::Rename)
        },
        Background {
            done: 0,
            pending: 2,
            ..record("f", Operation::Copy)
        },
        Background {
            done: 1,
            unknown: 1,
            ..record("g", Operation::Purge)
        },
    ];
    let mut app = open(records.clone());
    let text = cells(&render(&mut app, 110, 38));
    for label in [
        "新建文件夹",
        "已完成",
        "移动",
        "部分失败",
        "移入回收站",
        "还原",
        "已跳过",
        "重命名",
        "核查中",
        "等待中",
        "结果未确认",
        "Del移除记录",
        "c清除已结束",
    ] {
        assert!(text.contains(label), "{label} {text}");
    }
    assert!(app.background_progress().unwrap().contains("核查重命名"));
    key(&mut app, Down);
    update(&mut app, records[1..].to_vec());
    key(&mut app, Delete);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Write{write:Write::ClearBackground{jobs},..}] if jobs==&["b"])
    );
    let mut app = open(records);
    key(&mut app, Char('c'));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Write{write:Write::ClearBackground{jobs},..}] if jobs==&["a","b","c","d"])
    );
}

#[test]
fn double_click_opens_selected_detail_and_ignores_stale_pages() {
    let target = Background {
        total: 129,
        done: 128,
        ..record("target", Operation::Remove)
    };
    let mut app = open(vec![record("other", Operation::Copy), target.clone()]);
    render(&mut app, 80, 24);
    click(&mut app, Hit::BackgroundRow(1));
    assert!(app.take_requests().is_empty());
    click(&mut app, Hit::BackgroundRow(1));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::BackgroundPage(Some((id,0)))] if id=="target")
    );
    feedback::assert_dialog_feedback(&mut app, "正在读取详情…", true);
    let first = Background {
        offset: Some(0),
        issues: vec!["异常条目".into()],
        objects: vec!["第一项".into()],
        ..target.clone()
    };
    update(&mut app, vec![first]);
    let text = cells(&render(&mut app, 100, 30));
    assert!(text.contains("核对失败条目") && text.contains("第一项"));
    key(&mut app, PageDown);
    key(&mut app, PageUp);
    key(&mut app, KeyCode::End);
    feedback::assert_dialog_feedback(&mut app, "正在加载更多…", true);
    let waiting = cells(&render(&mut app, 80, 24));
    assert!(waiting.contains("正在加载更多") && waiting.contains("第一项"));
    update(
        &mut app,
        vec![Background {
            offset: Some(128),
            objects: vec!["末项".into()],
            ..target
        }],
    );
    assert!(cells(&render(&mut app, 80, 24)).contains("末项"));
    key(&mut app, KeyCode::Home);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::BackgroundPage(Some((_, 128)))]
    ));
    update(&mut app, vec![]);
    assert!(cells(&render(&mut app, 80, 24)).contains("记录已移除"));
    key(&mut app, Esc);
    assert!(cells(&render(&mut app, 80, 24)).contains("暂无后台操作"));
    key(&mut app, Tab);
    key(&mut app, Enter);
    assert!(app.dialogs.is_empty());
}

#[test]
fn scrolling_long_history_and_rechecking_never_resubmits_the_write() {
    let mut rows: Vec<_> = (0..32)
        .map(|i| record(&format!("job-{i}"), Operation::Move))
        .collect();
    rows[31].unknown = 1;
    rows[31].done = 1;
    let mut app = open(rows);
    for _ in 0..4 {
        key(&mut app, PageDown);
    }
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("32/32") && text.contains("job-31"));
    key(&mut app, Delete);
    assert!(app.take_requests().is_empty());
    key(&mut app, Enter);
    key(&mut app, Char('r'));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::BackgroundPage(Some((_,0))),Request::Write{write:Write::RecheckBackground{job},..}] if job=="job-31")
    );
}

#[test]
fn queued_activity_and_completion_notices_yield_to_the_exit_prompt() {
    let mut app = online(true);
    let queued = |id| Background {
        done: 0,
        pending: 2,
        ..record(id, Operation::Move)
    };
    update(&mut app, vec![queued("a"), queued("b")]);
    assert!(app.background_progress().unwrap().contains("等待移动"));
    key(&mut app, Char('q'));
    assert!(cells(&render(&mut app, 100, 30)).contains("后台操作2个尚未结束"));
    update(
        &mut app,
        vec![record("a", Operation::Move), record("b", Operation::Move)],
    );
    assert!(!app.dialogs.is_empty() && app.quit.is_none());
    key(&mut app, Esc);
    assert!(cells(&render(&mut app, 100, 30)).contains("已完成2个后台操作"));
}

#[test]
fn quit_counts_only_unfinished_background_batches() {
    let mut app = online(true);
    update(
        &mut app,
        vec![
            record("a", Operation::Copy),
            Background {
                pending: 2,
                done: 0,
                ..record("b", Operation::Move)
            },
        ],
    );
    key(&mut app, Char('q'));
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("还有1个后台操作未完成") && text.contains("后台操作可能中断"),
        "{text}"
    );
    assert!(!text.contains("排队0项") && !text.contains("自动同步"));
}

#[test]
fn background_summary_omits_empty_categories_but_keeps_progress() {
    let mut batch = record("a", Operation::Move);
    batch.done = 0;
    batch.pending = 2;
    assert!(batch.summary().is_empty());
    let mut app = open(vec![batch.clone()]);
    assert!(cells(&render(&mut app, 80, 24)).contains("0/2项"));
    batch.pending = 0;
    assert_eq!(batch.summary(), "失败 2 项");
    batch.skipped = 2;
    assert_eq!(batch.summary(), "跳过 2 项");
    batch.skipped = 1;
    batch.done = 1;
    assert_eq!(batch.summary(), "成功 1 项，跳过 1 项");
}
