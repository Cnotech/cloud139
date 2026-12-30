mod activity;
mod concurrency;
mod dialogs;
mod download;
mod feedback;
mod interaction;
mod layout;
mod paging;
mod picker;
mod recovery;
mod relogin;
mod rename;
mod search;
mod share;
mod sort;
mod submission;
mod upload;
#[cfg(windows)]
mod windows;

use super::{
    app::{App, Dialog, Hit, Page},
    screen,
};
use crate::protocol::{
    Account, Decision, Draft, Event, Item, Operation, Plan, PlanRow, Request, State, Status, Task,
    View, Write,
};
use crossterm::event::{
    Event as Input, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{Terminal, backend::TestBackend, style::Color};

fn key(app: &mut App, code: KeyCode) {
    app.input(Input::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn acknowledge(app: &mut App, requests: &[Request]) {
    let [Request::Write { id, .. }] = requests else {
        panic!("应只有一个写请求")
    };
    app.receive(Event::Receipt {
        background: None,
        id: id.clone(),
        accepted: true,
        message: "已接收".into(),
    });
}

fn click(app: &mut App, target: Hit) {
    let rect = app
        .hits
        .iter()
        .find(|(_, hit)| *hit == target)
        .expect("命中区域")
        .0;
    app.input(Input::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    }));
}

fn render(app: &mut App, width: u16, height: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    screen::draw(&mut terminal, app).unwrap();
    terminal
}

fn cells(terminal: &Terminal<TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            text.push_str(buffer[(x, y)].symbol());
        }
        text.push('\n');
    }
    // 宽字符的尾单元保留空格。
    text.replace(' ', "")
}

fn assert_row_spacing(app: &mut App, labels: &[&str]) {
    for (height, stride) in [(29, 1), (30, 2), (24, 1)] {
        let text = cells(&render(app, 100, height));
        let mut rows = text.lines().enumerate();
        let mut previous = None;
        for label in labels {
            let (y, _) = rows.find(|(_, line)| line.contains(label)).expect(label);
            if let Some(last) = previous {
                assert_eq!(y - last, stride, "{label}，终端高度 {height}");
            }
            previous = Some(y);
        }
    }
}

fn snapshot(app: &mut App, epoch: u64, account: Account, tasks: Vec<Task>) {
    app.receive(Event::Snapshot {
        epoch,
        username: (account == Account::Ready).then(|| format!("test-{epoch}")),
        account,
        state: State {
            totals: crate::protocol::Totals {
                query: app.pending_tasks.clone().unwrap_or_default(),
                files_changed: tasks.iter().filter(|t| t.status == Status::Done).count() as u64,
                ..Default::default()
            },
            limit: 5,
            revision: 1,
            tasks,
            rules: vec![],
        },
    });
}

fn online(local: bool) -> App {
    let mut app = App::new(local);
    app.receive(connected(local, env!("CARGO_PKG_VERSION")));
    snapshot(&mut app, 1, Account::Ready, Vec::new());
    app
}

fn connected(local: bool, version: &str) -> Event {
    Event::Connected {
        peer: "127.0.0.1:37654".into(),
        server_version: version.parse().unwrap(),
        config_path: "/服务主机/账号.toml".into(),
        home_dir: None,
        local,
    }
}

fn item(index: usize) -> Item {
    Item {
        id: format!("file-{index}"),
        path: format!("/我的文件{index}.txt"),
        name: format!("我的文件{index}.txt"),
        dir: false,
        size: Some(0),
        modified: Some(0),
        remaining_days: None,
    }
}

fn page(app: &mut App, view: u64, page: u32, items: Vec<Item>, more: bool) {
    app.receive(Event::Page {
        view,
        path: "/".into(),
        page,
        items,
        more,
        total: None,
    });
}

#[test]
fn scrolling_retains_selection_and_coalesces_next_page() {
    let mut app = online(true);
    let view = app.files.id;
    let startup = app.take_requests();
    assert!(matches!(
        &startup[..],
        [Request::Browse { page: 1, .. }, Request::Quota]
    ));
    page(&mut app, view, 1, (0..100).map(item).collect(), true);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::End);
    key(&mut app, KeyCode::Down);
    assert!(
        matches!(&app.take_requests()[..], [Request::Browse { view: request_view, page: 2, .. }] if *request_view == view)
    );
    app.receive(Event::PageError {
        view,
        message: "超时".into(),
    });
    assert_eq!(app.files.items.len(), 100);
    assert!(app.files.checked.contains("file-0"));
    assert_eq!(app.files.cursor.index, 100);
    let _ = render(&mut app, 80, 24);
    click(&mut app, Hit::Row(100));
    assert!(matches!(
        &app.take_requests()[..],
        [Request::Browse { page: 2, .. }]
    ));
    page(&mut app, view, 2, (100..200).map(item).collect(), true);
    assert_eq!(app.files.items.len(), 200);
    assert_eq!(app.files.cursor.index, 100);
    key(&mut app, KeyCode::End);
    key(&mut app, KeyCode::Enter);
    assert!(matches!(
        &app.take_requests()[..],
        [Request::Browse { page: 3, .. }]
    ));
    page(&mut app, view, 3, (200..230).map(item).collect(), false);
    assert_eq!(app.files.items.len(), 230);
    assert!(app.files.checked.contains("file-0"));
    assert!(!app.files.more);
}

#[test]
fn refresh_failure_preserves_previous_rows_and_rejects_old_responses() {
    let mut app = online(true);
    let previous = app.files.id;
    page(&mut app, previous, 1, vec![item(1)], true);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Char('r'));
    let view = app.files.id;
    assert_ne!(view, previous);
    page(&mut app, previous, 2, vec![item(2)], false);
    assert_eq!(app.files.items, vec![item(1)]);
    app.receive(Event::PageError {
        view,
        message: "超时".into(),
    });
    assert_eq!(app.files.items, vec![item(1)]);
    assert_eq!(app.files.cursor.index, 0);
    app.take_requests();
    key(&mut app, KeyCode::Char('d'));
    assert!(app.dialogs.is_empty());
    key(&mut app, KeyCode::Enter);
    assert!(
        matches!(&app.take_requests()[..], [Request::Browse { view: retry, page: 1, .. }] if *retry == view)
    );
    page(&mut app, view, 1, vec![item(1), item(3)], false);
    assert!(app.files.checked.contains("file-1"));
    assert!(!app.files.stale);
}

#[test]
fn cancel_preview_and_account_change_prevent_stale_submission() {
    let mut app = online(true);
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(0)], false);
    app.take_requests();
    key(&mut app, KeyCode::Delete);
    assert!(matches!(
        &app.take_requests()[..],
        [Request::Prepare(Draft {
            op: Operation::Remove,
            ..
        })]
    ));
    key(&mut app, KeyCode::Esc);
    assert!(matches!(&app.take_requests()[..], [Request::CancelPrepare]));
    let plan = Plan {
        metrics: vec![],
        available: None,
        offset: 0,
        id: "old".into(),
        rows: vec![],
        summary: "已生成".into(),
    };
    app.receive(Event::Preview(plan));
    assert!(app.dialogs.is_empty());
    assert!(matches!(&app.take_requests()[..], [Request::Discard(id)] if id == "old"));
    app.receive(Event::PrepareCancelled);
    key(&mut app, KeyCode::Delete);
    assert!(matches!(&app.take_requests()[..], [Request::Prepare(_)]));
    let plan = Plan {
        metrics: vec![],
        available: None,
        offset: 0,
        id: "new".into(),
        rows: vec![],
        summary: "已生成".into(),
    };
    app.receive(Event::Preview(plan));
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Review { button: 0, .. })
    ));
    snapshot(&mut app, 2, Account::Ready, vec![]);
    key(&mut app, KeyCode::Enter);
    assert!(
        !app.take_requests()
            .iter()
            .any(|req| matches!(req, Request::Write { .. }))
    );
}

#[test]
fn destructive_review_defaults_to_cancel_and_only_commits_once() {
    let mut app = online(true);
    let view = app.trash.id;
    key(&mut app, KeyCode::Char('4'));
    page(
        &mut app,
        view,
        1,
        vec![Item {
            remaining_days: Some(0),
            ..item(1)
        }],
        false,
    );
    app.take_requests();
    key(&mut app, KeyCode::Delete);
    key(&mut app, KeyCode::Delete);
    let requests = app.take_requests();
    assert!(matches!(
        &requests[..],
        [Request::Prepare(Draft {
            op: Operation::Purge,
            ..
        })]
    ));
    let plan = Plan {
        metrics: vec![],
        available: None,
        offset: 0,
        id: "purge-1".into(),
        summary: "准备永久删除".into(),
        rows: vec![PlanRow {
            source: item(1),
            target: "/".into(),
            note: String::new(),
            decision: Decision::Apply,
            // 即使连接的服务仍提供跳过选项，也不能在确认页改动范围。
            choices: vec![Decision::Apply, Decision::Skip],
        }],
    };
    app.receive(Event::Preview(plan.clone()));
    let terminal = render(&mut app, 100, 30);
    let text = cells(&terminal);
    assert!(
        text.contains("将永久删除1个文件")
            && text.contains("删除后无法恢复")
            && !text.contains("全部子项")
            && !text.contains("跳过")
    );
    key(&mut app, KeyCode::Char(' '));
    assert!(cells(&render(&mut app, 80, 24)).contains("将永久删除1个文件"));
    click(&mut app, Hit::PlanRow(0));
    click(&mut app, Hit::PlanRow(0));
    assert!(cells(&render(&mut app, 80, 24)).contains("将永久删除1个文件"));
    key(&mut app, KeyCode::Enter);
    assert!(matches!(&app.take_requests()[..], [Request::Discard(id)] if id == "purge-1"));
    key(&mut app, KeyCode::Delete);
    app.take_requests();
    app.receive(Event::Preview(plan));
    key(&mut app, KeyCode::Delete);
    key(&mut app, KeyCode::F(9));
    render(&mut app, 60, 18);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    assert!(app.take_requests().is_empty());
    render(&mut app, 80, 24);
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    let [
        Request::Write {
            id,
            write: Write::Commit { plan, decisions },
        },
    ] = &requests[..]
    else {
        panic!("应只提交一次")
    };
    assert_eq!(plan, "purge-1");
    assert_eq!(decisions, &[Decision::Apply]);
    let record = crate::protocol::Background {
        job: "原批次".into(),
        op: Operation::Purge,
        total: 1,
        done: 0,
        pending: 1,
        running: 1,
        checking: 0,
        unknown: 0,
        skipped: 0,
        label: "我的文件1.txt".into(),
        offset: Some(0),
        objects: vec!["1. 我的文件1.txt · 进行中".into()],
        issues: vec![],
    };
    app.receive(Event::Receipt {
        id: id.clone(),
        accepted: true,
        background: Some(record.clone()),
        message: String::new(),
    });
    assert!(app.dialogs.is_empty());
    assert!(cells(&render(&mut app, 80, 24)).contains("正在永久删除"));
    assert!(app.notice.is_none());
    key(&mut app, KeyCode::Char('2'));
    assert_eq!(app.page, Page::Transfers);
    assert!(app.tasks.is_empty());
    click(&mut app, Hit::Key(KeyCode::F(8)));
    key(&mut app, KeyCode::Enter);
    assert!(cells(&render(&mut app, 80, 24)).contains("后台操作详情"));
    app.receive(Event::Receipt {
        id: id.clone(),
        accepted: true,
        background: Some(crate::protocol::Background {
            pending: 0,
            running: 0,
            unknown: 1,
            objects: vec![],
            issues: vec!["1. 我的文件1.txt · 结果未确认".into()],
            ..record
        }),
        message: String::new(),
    });
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("结果未确认") && text.contains("r重新查询"));
    app.take_requests();
    key(&mut app, KeyCode::Char('r'));
    assert!(
        matches!(&app.take_requests()[..],[Request::Write { write:Write::RecheckBackground {job}, ..}] if job=="原批次")
    );
}

#[test]
fn background_progress_yields_to_feedback_and_never_merges_records() {
    use crate::protocol::{Background, Totals};
    let mut app = online(true);
    app.take_requests();
    let first = Background {
        job: "first".into(),
        op: Operation::Copy,
        label: "资料".into(),
        total: 129,
        done: 3,
        pending: 126,
        running: 1,
        checking: 0,
        unknown: 0,
        skipped: 0,
        offset: None,
        objects: vec![],
        issues: vec![],
    };
    let second = Background {
        job: "second".into(),
        running: 0,
        done: 0,
        pending: 129,
        ..first.clone()
    };
    let update = |background| Event::Snapshot {
        epoch: 1,
        account: Account::Ready,
        username: None,
        state: State {
            totals: Totals {
                background,
                ..Default::default()
            },
            limit: 5,
            revision: 1,
            tasks: vec![],
            rules: vec![],
        },
    };
    app.receive(update(vec![first.clone(), second.clone()]));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("正在复制…3/129项") && text.contains("另有1个后台操作"));
    assert!(!text.contains("F8"));
    app.notify(super::app::NoticeKind::Success, "已刷新");
    assert!(cells(&render(&mut app, 80, 24)).contains("已刷新"));
    app.expire_notice(std::time::Instant::now() + std::time::Duration::from_secs(4));
    assert!(cells(&render(&mut app, 80, 24)).contains("正在复制"));
    key(&mut app, KeyCode::F(8));
    key(&mut app, KeyCode::Char('c'));
    key(&mut app, KeyCode::Delete);
    assert!(app.take_requests().is_empty());
    key(&mut app, KeyCode::Enter);
    app.receive(update(vec![
        Background {
            offset: Some(0),
            objects: vec!["1. 甲".into(), "2. 乙".into()],
            issues: vec!["3. 丙".into(), "4. 丁".into()],
            ..first.clone()
        },
        second.clone(),
    ]));
    assert_row_spacing(&mut app, &["3.丙", "4.丁"]);
    assert_row_spacing(&mut app, &["1.甲", "2.乙"]);
    key(&mut app, KeyCode::End);
    assert!(matches!(app.take_requests().as_slice(),[
        Request::BackgroundPage(Some((id,0))),Request::BackgroundPage(Some((next,128)))
    ] if id=="first" && id==next));
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Esc);
    app.receive(Event::Disconnected("断线".into()));
    assert!(!cells(&render(&mut app, 80, 24)).contains("正在复制"));
    let finished = vec![
        Background {
            pending: 0,
            done: 129,
            running: 0,
            ..first
        },
        Background {
            pending: 0,
            done: 128,
            ..second
        },
    ];
    app.receive(update(finished.clone()));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("2个后台操作已结束，1个需核对"));
    assert!(!text.contains("F8"));
    app.receive(update(finished));
    assert!(cells(&render(&mut app, 80, 24)).contains("2个后台操作已结束"));
    app.expire_notice(std::time::Instant::now() + std::time::Duration::from_secs(6));
    assert!(
        cells(&render(&mut app, 80, 24))
            .lines()
            .last()
            .unwrap()
            .is_empty()
    );
    key(&mut app, KeyCode::F(8));
    assert!(matches!(app.dialogs.last(), Some(Dialog::Background(_))));
    snapshot(&mut app, 2, Account::Ready, vec![]);
    assert!(app.totals.background.is_empty() && app.background_notice.is_none());
}

#[test]
fn remote_paste_never_resolves_client_paths_and_forms_treat_text_as_data() {
    let mut app = online(false);
    app.take_requests();
    app.input(Input::Paste("C:\\Same\\中文 文件.txt\n".into()));
    assert!(app.dialogs.is_empty());
    assert!(app.take_requests().is_empty());
    key(&mut app, KeyCode::Char('u'));
    assert!(
        matches!(&app.take_requests()[..], [Request::Browse { query: View::Local(path), .. }] if path.is_empty())
    );
    key(&mut app, KeyCode::F(8));
    app.input(Input::Paste("qpr中文".into()));
    assert!(
        matches!(app.dialogs.last(), Some(Dialog::Input { value, .. }) if value.ends_with("qpr中文"))
    );
    assert!(app.take_requests().is_empty());
    assert!(app.quit.is_none());
}

#[test]
fn display_handles_size_layout_and_100_percent_without_confirmed_status() {
    let mut app = online(true);
    let view = app.files.id;
    let invalid = Item {
        path: "/测试\u{1b}名.txt".into(),
        ..item(2)
    };
    page(&mut app, view, 1, vec![invalid], false);
    for (width, height) in [(80, 24), (100, 30), (120, 36)] {
        app.color = false;
        app.emoji = false;
        let terminal = render(&mut app, width, height);
        let found = cells(&terminal);
        assert!(found.contains("1970-01-0108:00:00"));
        assert!(found.contains("0B"));
        assert!(found.contains(r"/测试\u{1b}名.txt"));
        assert!(!found.contains('📁'));
        assert!(
            terminal
                .backend()
                .buffer()
                .content
                .iter()
                .all(|cell| cell.fg == Color::Reset)
        );
    }
    let task = Task {
        evidence: Default::default(),
        op: Operation::Upload,
        id: "t".into(),
        job: "j".into(),
        rule: None,
        name: "测试任务".into(),
        source: "/来源".into(),
        target: "/目标".into(),
        status: Status::Running,
        bytes: 123,
        total: Some(123),
        detail: String::new(),
        revision: 1,
    };
    snapshot(&mut app, 1, Account::Ready, vec![task]);
    key(&mut app, KeyCode::Char('2'));
    let terminal = render(&mut app, 100, 30);
    let text = cells(&terminal);
    assert!(text.contains("进行中1"));
    assert!(text.contains("100%"));
    assert!(text.contains("并行任务数5"));
    key(&mut app, KeyCode::Char('q'));
    assert!(app.quit.is_none());
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Text { button: 0, .. })
    ));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("进行中1项"));
    assert!(text.contains("退出后，未完成的传输将暂停"));
    assert!(!text.contains("服务端") && !text.contains("会话"));
    key(&mut app, KeyCode::Enter);
    assert!(app.quit.is_none());
    key(&mut app, KeyCode::Char('q'));
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.quit, Some(super::app::Quit::Server));
}

#[test]
fn account_login_clears_verification_when_switching_to_qr() {
    let mut app = App::new(true);
    app.receive(connected(true, env!("CARGO_PKG_VERSION")));
    let verifying = crate::protocol::VERIFYING_ACCOUNT;
    snapshot(&mut app, 0, Account::Invalid(verifying.into()), vec![]);
    assert!(cells(&render(&mut app, 80, 24)).contains(verifying));
    snapshot(&mut app, 1, Account::Missing, vec![]);
    let requests = app.take_requests();
    let [Request::Login { id, token: None }] = requests.as_slice() else {
        panic!("应仅发起一次扫码")
    };
    app.receive(Event::Login {
        id: *id,
        status: crate::protocol::LoginStatus::Qr("https://localhost/simulation".into()),
    });
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("等待扫码") && text.contains('█'));
    assert!(!text.contains(verifying));
}

#[test]
fn account_login_shows_one_client_request_and_disconnect_discards_qr() {
    let mut app = App::new(true);
    let screen = render(&mut app, 80, 24);
    assert!(cells(&screen).contains("正在连接"));
    app.receive(Event::Connected {
        peer: "127.0.0.1:1234".into(),
        server_version: env!("CARGO_PKG_VERSION").parse().unwrap(),
        config_path: "/服务主机/账号.toml".into(),
        home_dir: None,
        local: true,
    });
    snapshot(&mut app, 1, Account::Missing, vec![]);
    snapshot(&mut app, 1, Account::Missing, vec![]);
    let waiting = cells(&render(&mut app, 80, 24));
    assert!(waiting.contains("正在获取二维码"));
    assert!(!waiting.contains("正在读取服务状态"));
    let requests = app.take_requests();
    let [Request::Login { id, token: None }] = requests.as_slice() else {
        panic!("应仅发起一次扫码")
    };
    app.receive(Event::Login {
        id: *id,
        status: crate::protocol::LoginStatus::Qr("https://localhost/simulation".into()),
    });
    let screen = render(&mut app, 80, 24);
    assert!(cells(&screen).contains("等待扫码"));
    assert!(!cells(&screen).contains("正在读取服务状态"));
    assert!(cells(&screen).contains('█'));
    assert!(!cells(&screen).contains("localhost/simulation"));
    app.receive(Event::Disconnected("断线".into()));
    assert_eq!(app.page, Page::Files);
    assert!(app.dialogs.is_empty());
    assert!(cells(&render(&mut app, 80, 24)).contains("断线"));
    app.receive(connected(true, env!("CARGO_PKG_VERSION")));
    snapshot(&mut app, 1, Account::Missing, vec![]);
    assert!(!cells(&render(&mut app, 80, 24)).contains("断线"));
}

#[test]
fn sync_conflict_details_request_fresh_evidence_and_explicit_resolution() {
    let mut app = online(true);
    let task = Task {
        evidence: Default::default(),
        op: Operation::Download,
        id: "conflict".into(),
        job: "sync-job".into(),
        rule: Some("rule".into()),
        name: "冲突文件.txt".into(),
        source: "/同步/冲突文件.txt".into(),
        target: "C:\\同步\\冲突文件.txt".into(),
        status: Status::Skipped,
        bytes: 0,
        total: Some(4),
        detail: "目标端已变化或证据不足，已保留两端文件".into(),
        revision: 2,
    };
    app.take_requests();
    snapshot(&mut app, 1, Account::Ready, vec![task]);
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Enter);
    let screen = render(&mut app, 100, 30);
    let visible = cells(&screen);
    assert!(visible.contains("来源：/同步/冲突文件.txt"));
    assert!(visible.contains("目标：C:\\同步\\冲突文件.txt"));
    assert!(visible.contains("c处理冲突"));
    click(&mut app, Hit::DialogButton(2));
    assert!(
        matches!(&app.take_requests()[..], [Request::PrepareConflict { task }] if task == "conflict")
    );
    app.receive(Event::Preview(Plan {
        metrics: vec![],
        available: None,
        offset: 0,
        id: "fresh-conflict".into(),
        summary: "预览已复核当前目标版本".into(),
        rows: vec![PlanRow {
            source: item(1),
            target: "C:\\同步\\冲突文件.txt".into(),
            note: "目标有独立改动".into(),
            decision: Decision::Skip,
            choices: vec![Decision::Skip, Decision::Overwrite],
        }],
    }));
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Review {
            button: 0,
            conflict_task: Some(_),
            ..
        })
    ));
    let preview = cells(&render(&mut app, 80, 24));
    assert!(
        preview.contains("处理同步冲突")
            && preview.contains("目标有独立改动")
            && preview.contains("(●)跳过本次")
    );
    assert_row_spacing(&mut app, &["跳过本次", "使用个人云版本"]);
    key(&mut app, KeyCode::Char(' '));
    let overwrite = cells(&render(&mut app, 80, 24));
    assert!(overwrite.contains("(●)使用个人云版本覆盖本地文件") && overwrite.contains("确认覆盖"));
    key(&mut app, KeyCode::Right);
    click(&mut app, Hit::ConflictChoice(0));
    assert!(
        matches!(app.dialogs.last(),Some(Dialog::Review{button:0,decisions,..}) if decisions==&[Decision::Skip])
    );
    key(&mut app, KeyCode::Up);
    assert!(cells(&render(&mut app, 80, 24)).contains("确认覆盖"));
    key(&mut app, KeyCode::Down);
    assert!(cells(&render(&mut app, 80, 24)).contains("(●)跳过本次"));
    if let Some(Dialog::Review { plan, .. }) = app.dialogs.last_mut() {
        plan.rows[0]
            .choices
            .extend([Decision::KeepBoth, Decision::Rename(String::new())]);
    }
    assert_row_spacing(
        &mut app,
        &["跳过本次", "使用个人云版本", "保留两份", "另存为"],
    );
    let full = cells(&render(&mut app, 80, 30));
    assert!(full.contains("↑↓选择处理方式") && !full.contains("数字键"));
    for n in '1'..='9' {
        key(&mut app, KeyCode::Char(n));
    }
    assert_eq!(cells(&render(&mut app, 80, 30)), full);
    click(&mut app, Hit::ConflictChoice(1));
    key(&mut app, KeyCode::F(9));
    assert!(app.take_requests().is_empty());
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    assert!(matches!(&app.take_requests()[..],
        [Request::Write { write: Write::Commit { plan, decisions }, .. }]
        if plan == "fresh-conflict" && decisions == &[Decision::Overwrite]
    ));
}

#[test]
fn completion_bursts_refresh_once_more_after_the_pending_page() {
    let mut app = online(true);
    app.take_requests();
    let view = app.files.id;
    page(&mut app, view, 1, vec![], false);
    let send = |app: &mut App, count, path: &str| {
        app.receive(Event::Snapshot {
            epoch: 1,
            username: None,
            account: Account::Ready,
            state: State {
                totals: crate::protocol::Totals {
                    files_changed: count,
                    changed_paths: vec![path.into()],
                    ..Default::default()
                },
                limit: 5,
                revision: count,
                tasks: vec![],
                rules: vec![],
            },
        });
    };
    send(&mut app, 1, "/other/file");
    assert!(matches!(app.take_requests().as_slice(), [Request::Quota]));
    send(&mut app, 2, "/a");
    send(&mut app, 3, "/b");
    assert!(app.files.stale);
    assert!(app.take_requests().is_empty());
    let now = std::time::Instant::now() + std::time::Duration::from_secs(2);
    app.expire_notice(now);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Browse { .. }, Request::Quota]
    ));
    send(&mut app, 4, "/c");
    let view = app.files.id;
    app.expire_notice(now + std::time::Duration::from_secs(2));
    assert!(matches!(app.take_requests().as_slice(), [Request::Quota]));
    page(&mut app, view, 1, vec![], false);
    assert!(app.files.stale);
    app.expire_notice(now + std::time::Duration::from_secs(4));
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Browse { .. }]
    ));
}

#[test]
fn damaged_default_config_shows_recovery_once_on_the_correct_host() {
    for local in [true, false] {
        let mut app = App::new(local);
        app.receive(connected(local, env!("CARGO_PKG_VERSION")));
        snapshot(
            &mut app,
            1,
            Account::Invalid(crate::protocol::INVALID_DEFAULT_CONFIG.into()),
            vec![],
        );
        for icons in [true, false] {
            app.emoji = icons;
            let text = cells(&render(&mut app, 80, 24));
            assert_eq!(text.matches("cloud139clean").count(), 1, "{text}");
            assert_eq!(text.contains("服务主机"), !local);
            assert_eq!(text.contains("💡"), icons);
            assert!(text.contains("仅删除损坏的配置文件后重新登录"));
        }
    }
}
