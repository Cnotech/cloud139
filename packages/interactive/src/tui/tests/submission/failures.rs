use super::*;
use crate::protocol::{Filter, LoginStatus, TaskQuery};

fn only_request(app: &mut App) -> Request {
    let mut requests = app.take_requests();
    assert_eq!(requests.len(), 1);
    requests.pop().unwrap()
}

fn upload(app: &mut App) -> Draft {
    app.input(Input::Paste("报告.txt".into()));
    let Request::Prepare(draft) = only_request(app) else {
        panic!("应请求预览")
    };
    draft
}

#[test]
fn lost_cancellation_blocks_new_checks_and_discards_late_previews() {
    let mut app = files(0);
    let draft = upload(&mut app);
    key(&mut app, Esc);
    let cancel = only_request(&mut app);
    assert!(matches!(cancel, Request::CancelPrepare));
    app.send_failed(cancel);
    assert!(matches!(only_request(&mut app), Request::CancelPrepare));
    assert!(app.notice.as_ref().unwrap().text.contains("未发送"));
    app.expire_notice(std::time::Instant::now() + std::time::Duration::from_secs(10));
    app.input(Input::Paste("第二份.txt".into()));
    assert!(app.take_requests().is_empty() && app.notice.as_ref().unwrap().text.contains("取消"));
    app.receive(Event::Preview(plan(vec![row(
        draft.sources[0].clone(),
        "/报告.txt".into(),
    )])));
    assert!(matches!(only_request(&mut app), Request::Discard(_)));
    app.receive(Event::PrepareCancelled);
    let next = upload(&mut app);
    app.send_failed(Request::Prepare(next.clone()));
    assert!(matches!(app.dialogs.last(),Some(Dialog::Checking(check)) if check.error.is_some()));
    key(&mut app, Enter);
    assert!(matches!(only_request(&mut app),Request::Prepare(retry) if retry==next));
}

#[test]
fn incomplete_or_unsent_preview_page_requires_new_check_before_commit() {
    for incomplete in [true, false] {
        let mut app = files(0);
        let draft = upload(&mut app);
        let preview = plan(
            (0..=PLAN_PAGE)
                .map(|i| row(item(i), format!("/file{i}")))
                .collect(),
        );
        app.receive(Event::Preview(preview));
        key(&mut app, KeyCode::End);
        let page = only_request(&mut app);
        assert!(matches!(
            page,
            Request::PreviewPage {
                offset: PLAN_PAGE,
                ..
            }
        ));
        if incomplete {
            app.receive(Event::PreviewPage {
                plan: "plan".into(),
                offset: PLAN_PAGE,
                rows: vec![],
            });
        } else {
            app.send_failed(page);
        }
        assert!(app.dialog_error.is_some());
        assert!(cells(&render(&mut app, 100, 30)).contains("重新检查"));
        key(&mut app, Char('y'));
        assert!(app.take_requests().is_empty());
        key(&mut app, Char('r'));
        assert!(
            matches!(app.take_requests().as_slice(),[Request::Discard(_),Request::Prepare(retry)] if retry==&draft)
        );
    }
}

#[test]
fn upload_back_and_target_change_release_only_superseded_plans() {
    for back in [false, true] {
        let mut app = files(0);
        let draft = upload(&mut app);
        app.receive(Event::Preview(plan(vec![row(
            draft.sources[0].clone(),
            "/报告.txt".into(),
        )])));
        key(&mut app, Char('t'));
        assert!(matches!(only_request(&mut app), Request::Browse { .. }));
        key(&mut app, Esc);
        assert!(
            matches!(app.dialogs.last(), Some(Dialog::Review { .. }))
                && app.take_requests().is_empty()
        );
        if back {
            key(&mut app, KeyCode::Backspace);
            assert!(matches!(
                app.take_requests().as_slice(),
                [
                    Request::Discard(_),
                    Request::Browse {
                        query: View::Local(_),
                        ..
                    }
                ]
            ));
            assert!(
                matches!(app.dialogs.last(),Some(Dialog::Picker(p)) if p.selected==draft.sources && p.cloud_target.as_ref()==Some(&draft.target))
            );
        } else {
            key(&mut app, Char('t'));
            let Request::Browse { view, .. } = only_request(&mut app) else {
                panic!("应打开目标目录")
            };
            app.receive(Event::Page {
                view,
                path: "/其他".into(),
                page: 1,
                items: vec![],
                more: false,
                total: None,
            });
            key(&mut app, F(9));
            assert!(
                matches!(app.take_requests().as_slice(),[Request::Discard(_),Request::Prepare(new)] if new.sources==draft.sources && new.target=="/其他")
            );
        }
    }
}

#[test]
fn download_conflict_rename_validates_leaf_and_rejected_commit_stays_in_review() {
    let mut app = files(1);
    select_target(&mut app, 'd');
    let mut conflict = row(item(0), "/目标/报告.txt".into());
    conflict.decision = Decision::Skip;
    conflict.choices = vec![
        Decision::Skip,
        Decision::Rename(String::new()),
        Decision::Overwrite,
    ];
    let mut preview = plan(vec![conflict]);
    preview.available = Some(1024);
    app.receive(Event::Preview(preview));
    key(&mut app, Char(' '));
    key(&mut app, Char('/'));
    key(&mut app, Enter);
    assert!(app.message.contains("单个名称") && app.take_requests().is_empty());
    app.input(Input::Key(KeyEvent::new(Char('u'), KeyModifiers::CONTROL)));
    app.input(Input::Paste("另存.txt".into()));
    key(&mut app, Enter);
    assert!(cells(&render(&mut app, 100, 30)).contains("另存.txt"));
    key(&mut app, Char('y'));
    let request = only_request(&mut app);
    assert!(
        matches!(&request,Request::Write{write:Write::Commit{decisions,..},..} if decisions==&[Decision::Rename("另存.txt".into())])
    );
    feedback::assert_dialog_feedback(&mut app, "正在提交…", true);
    app.send_failed(request);
    feedback::assert_dialog_feedback(&mut app, "请求暂未发送，请重试", false);
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Review { button: 0, .. })
    ));
    assert!(app.dialog_error.is_some() && app.submitting.is_none());
    key(&mut app, Char('y'));
    assert!(app.take_requests().is_empty());
}

#[test]
fn preview_with_invalid_first_offset_never_reaches_submission() {
    let mut app = files(1);
    select_target(&mut app, 'd');
    let mut preview = plan(vec![row(item(0), "/目标/a".into())]);
    preview.offset = PLAN_PAGE;
    app.receive(Event::Preview(preview.clone()));
    assert!(matches!(only_request(&mut app), Request::Discard(_)));
    assert!(app.message.contains("不完整"));
    app.receive(Event::Preview(preview));
    assert!(matches!(only_request(&mut app), Request::Discard(_)));
    assert!(app.submitting.is_none());
}

#[test]
fn only_the_latest_filter_send_failure_restores_the_last_confirmed_scope() {
    let mut app = files(1);
    app.totals.query = TaskQuery {
        filter: Filter::Done,
        rule: Some("rule".into()),
        ..Default::default()
    };
    key(&mut app, Char('2'));
    key(&mut app, Char('f'));
    let first = only_request(&mut app);
    key(&mut app, Char('f'));
    let second = only_request(&mut app);
    app.send_failed(first);
    assert!(app.pending_tasks.is_some());
    app.send_failed(second);
    assert!(app.pending_tasks.is_none());
    assert_eq!(app.filter, Filter::Done);
    assert_eq!(app.rule_scope.as_deref(), Some("rule"));
    assert!(app.notice.unwrap().text.contains("未发送"));
}

#[test]
fn failed_login_confirmation_cancels_the_attempt_and_keeps_the_dialog() {
    let mut app = App::new(true);
    app.receive(connected(true, env!("CARGO_PKG_VERSION")));
    snapshot(&mut app, 1, Account::Missing, vec![]);
    let Request::Login { id, .. } = only_request(&mut app) else {
        panic!("应发起扫码")
    };
    app.receive(Event::Login {
        id,
        status: LoginStatus::Verified,
    });
    let save = only_request(&mut app);
    assert!(matches!(save,Request::SaveLogin(i) if i==id));
    app.send_failed(save);
    let cancel = only_request(&mut app);
    assert!(matches!(cancel, Request::LoginCancel));
    app.send_failed(cancel);
    assert!(matches!(only_request(&mut app), Request::LoginCancel));
    assert!(
        matches!(app.dialogs.last(),Some(Dialog::Login(l)) if l.failed && !l.committing && l.pending.is_none())
    );
    app.receive(Event::Login {
        id,
        status: LoginStatus::Verified,
    });
    assert!(app.take_requests().is_empty());
}

#[test]
fn expired_account_clears_both_selections_and_pending_writes_before_relogin() {
    let mut app = files(1);
    key(&mut app, Char(' '));
    key(&mut app, Char('4'));
    let id = app.trash.id;
    page(&mut app, id, 1, vec![item(2)], false);
    key(&mut app, Char(' '));
    assert!(!app.trash.checked.is_empty() && !app.files.checked.is_empty());
    app.take_requests();
    key(&mut app, Delete);
    app.receive(Event::Preview(plan(vec![row(item(2), String::new())])));
    key(&mut app, Char('y'));
    assert!(app.submitting.is_some());
    snapshot(&mut app, 1, Account::Expired, vec![]);
    assert!(app.files.checked.is_empty() && app.trash.checked.is_empty());
    assert!(app.dialogs.is_empty() && app.submitting.is_none() && !app.ready());
    assert!(app.message.contains("失效"));
    snapshot(&mut app, 2, Account::Invalid("配置错误".into()), vec![]);
    assert_eq!(app.message, "配置错误");
    app.take_requests();
    snapshot(&mut app, 3, Account::Ready, vec![]);
    assert!(matches!(
        app.take_requests().as_slice(),
        [
            Request::Browse {
                query: View::Directory(_),
                ..
            },
            Request::Quota,
            Request::Browse {
                query: View::Trash,
                ..
            }
        ]
    ));
}

#[test]
fn stopping_and_fatal_disconnect_have_distinct_exit_states() {
    let mut app = files(1);
    app.receive(Event::Heartbeat);
    assert!(app.connected && app.quit.is_none());
    app.receive(Event::ServerStopping);
    assert_eq!(app.quit, Some(crate::tui::app::Quit::ServerStopping));
    assert!(app.fatal.is_none());
    let mut app = files(1);
    upload(&mut app);
    app.receive(Event::Fatal("服务不兼容".into()));
    assert!(!app.connected && app.dialogs.is_empty() && app.quit.is_none());
    assert_eq!(app.fatal.as_deref(), Some("服务不兼容"));
}
