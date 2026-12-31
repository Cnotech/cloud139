use super::*;
use std::time::{Duration, Instant};

#[test]
fn unbound_escape_shows_a_temporary_exit_hint_on_every_page() {
    for number in ['1', '2', '3', '4', '6', 'h'] {
        let mut app = online(true);
        app.color = true;
        key(&mut app, KeyCode::Char(number));
        for r in app.take_requests() {
            if let Request::Share { id, .. } = r {
                app.receive(Event::Share {
                    id,
                    reply: crate::protocol::share::Reply::List {
                        records: vec![],
                        total: 0,
                    },
                });
            }
        }
        let now = Instant::now();
        for _ in 0..2 {
            key(&mut app, KeyCode::Esc);
            let screen = render(&mut app, 80, 24);
            let text = cells(&screen);
            assert_eq!(text.lines().last(), Some("按q退出"));
            for x in [2, 5, 7, 9] {
                assert_eq!(
                    screen.backend().buffer()[(x, 23)].fg,
                    Color::Rgb(226, 185, 124)
                );
            }
            assert!(app.quit.is_none() && app.dialogs.is_empty());
            assert!(app.take_requests().is_empty());
        }
        assert!(!app.expire_notice(now + Duration::from_secs(2)));
        assert!(app.expire_notice(Instant::now() + Duration::from_secs(3)));
        assert!(app.notice.is_none());
        key(&mut app, KeyCode::Char('q'));
        assert!(app.quit.is_some());
    }
}

#[test]
fn escape_handles_the_current_focus_and_selection_before_showing_an_exit_hint() {
    use KeyCode::{Char, Esc, Left, Tab};
    for number in ['1', '4'] {
        let mut app = online(true);
        key(&mut app, Char(number));
        let id = if number == '1' {
            app.files.id
        } else {
            app.trash.id
        };
        page(&mut app, id, 1, vec![item(1)], false);
        for code in [Left, Tab, Char('?'), Char(' ')] {
            key(&mut app, code);
            key(&mut app, Esc);
            assert!(app.notice.is_none());
            assert!(!app.nav && app.tools.is_none() && app.dialogs.is_empty());
        }
        assert!(app.files.checked.is_empty() && app.trash.checked.is_empty());
        key(&mut app, Esc);
        assert_eq!(app.notice.as_ref().unwrap().text, "按 q 退出");
    }
}

#[test]
fn escape_hint_preserves_receipts_and_yields_to_new_feedback() {
    use super::super::app::NoticeKind;
    let mut app = online(true);
    key(&mut app, KeyCode::Esc);
    app.notify(NoticeKind::Success, "已刷新");
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.notice.as_ref().unwrap().text, "已刷新");
}

#[test]
fn manual_refresh_waits_then_shows_a_scoped_result_even_for_empty_directories() {
    for trash in [false, true] {
        let mut app = online(true);
        if trash {
            key(&mut app, KeyCode::Char('4'));
        }
        let view = |app: &App| if trash { app.trash.id } else { app.files.id };
        let id = view(&app);
        page(&mut app, id, 1, vec![], false);
        let now = Instant::now();
        key(&mut app, KeyCode::F(5));
        let id = view(&app);
        assert!(!app.expire_notice(now + Duration::from_millis(490)));
        assert!(!cells(&render(&mut app, 80, 24)).contains("正在刷新"));
        assert!(app.expire_notice(now + Duration::from_millis(600)));
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.lines().last().unwrap().contains("正在刷新"));
        assert!(!text.contains("正在加载"));
        app.receive(Event::PageError {
            view: id,
            message: "连接超时".into(),
        });
        let text = cells(&render(&mut app, 80, 24));
        assert_eq!(text.matches("连接超时").count(), 1);
        assert!(text.lines().last().unwrap().contains("刷新失败，连接超时"));
        key(&mut app, KeyCode::Enter);
        let retry = view(&app);
        page(&mut app, retry, 1, vec![item(1)], false);
        assert!(
            cells(&render(&mut app, 80, 24))
                .lines()
                .last()
                .unwrap()
                .contains("已刷新")
        );
        assert!(app.expire_notice(now + Duration::from_secs(4)));
        key(&mut app, KeyCode::F(5));
        let late = view(&app);
        key(&mut app, KeyCode::Char('6'));
        page(&mut app, late, 1, vec![item(1)], false);
        assert!(app.notice.is_none());
    }
}

#[test]
fn automatic_refresh_keeps_rows_without_announcing_success() {
    let mut app = online(true);
    let root = app.files.id;
    page(&mut app, root, 1, vec![item(1), item(2)], false);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Done)],
    );
    app.expire_notice(Instant::now() + Duration::from_secs(1));
    let text = cells(&render(&mut app, 100, 30));
    assert!(text.contains("我的文件2.txt") && !text.contains("正在刷新"));
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(2)], false);
    assert_eq!(app.files.cursor.index, 0);
    assert_eq!(app.files.checked.len(), 1);
    assert!(app.notice.is_none());
}

#[test]
fn more_menu_keeps_copy_failure_for_retry_then_closes_with_a_footer_notice() {
    use super::super::app::NoticeKind;
    for dir in [false, true] {
        let mut app = online(true);
        let id = app.files.id;
        let target = Item {
            dir,
            path: format!("/{}/资料 1", "长目录".repeat(30)),
            ..item(1)
        };
        page(&mut app, id, 1, vec![target.clone()], false);
        app.take_requests();
        key(&mut app, KeyCode::F(10));
        render(&mut app, 80, 24);
        if dir {
            key(&mut app, KeyCode::Char('p'));
        } else {
            click(&mut app, Hit::DialogButton(3));
        }
        assert_eq!(app.clipboard.take().as_ref(), Some(&target.path));
        app.copy_notice(NoticeKind::Error, "复制失败");
        assert!(app.notice.is_none());
        for height in [24, 30] {
            let text = cells(&render(&mut app, 80, height));
            assert!(text.contains("›复制路径p") && text.contains("复制失败"));
            assert!(text.contains("上传u") && text.contains("Esc关闭"));
        }
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.clipboard.take().as_ref(), Some(&target.path));
        app.copy_notice(NoticeKind::Success, "已向终端请求复制路径");
        assert!(app.dialogs.is_empty());
        let screen = render(&mut app, 80, 24);
        let text = cells(&screen);
        assert!(!text.contains("更多操作") && !text.contains("复制失败"));
        assert_eq!(text.matches("已向终端请求复制路径").count(), 1);
        assert_eq!(text.lines().last(), Some("✓已向终端请求复制路径"));
        assert_eq!(screen.backend().buffer()[(2, 23)].symbol(), "✓");
        assert!(app.expire_notice(Instant::now() + Duration::from_secs(4)));
        let text = cells(&render(&mut app, 80, 24));
        assert!(!text.contains("已向终端请求复制路径"));
        assert!(app.notice.is_none() && app.take_requests().is_empty());
    }
}

#[test]
fn copy_feedback_expires_inside_task_target_without_closing_them() {
    let mut app = online(true);
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Unknown)],
    );
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char('t'));
    key(&mut app, KeyCode::Char('c'));
    assert_eq!(app.clipboard.take().as_deref(), Some("/旧工程目录"));
    app.copy_notice(super::super::app::NoticeKind::Error, "复制失败");
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("任务目标") && text.contains("复制失败") && text.contains("复制路径"),
        "{text}"
    );
    assert!(app.notice.is_none());
    assert!(app.expire_notice(Instant::now() + Duration::from_secs(6)));
    let text = cells(&render(&mut app, 80, 24));
    assert!(!text.contains("复制失败") && text.contains("复制路径"));
}

// 按钮在提交时隐藏，直接检查消息出现次数、颜色及其与分隔线的相对位置。
pub(super) fn assert_dialog_feedback(app: &mut App, message: &str, pending: bool) {
    app.color = true;
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let frame = render(app, w, h);
        let text = cells(&frame);
        assert_eq!(text.matches(message).count(), 1, "{text}");
        let y = text
            .lines()
            .position(|line| line.contains(message))
            .unwrap() as u16;
        let buffer = frame.backend().buffer();
        let x = (0..w)
            .find(|&x| buffer[(x, y + 1)].symbol() == "─")
            .expect("提示行下方应为操作栏分隔线");
        let cell = &buffer[(x, y)];
        assert!(message.starts_with(cell.symbol()), "{text}");
        let color = if pending {
            Color::Rgb(226, 185, 124)
        } else {
            Color::Rgb(230, 161, 148)
        };
        assert_eq!(cell.fg, color, "{text}");
        if app.submitting.is_some() {
            assert!(app.hits.is_empty());
            assert!(!frame.backend().cursor_visible());
        }
    }
}

#[test]
fn task_menu_keeps_submission_error_and_retry_on_one_line() {
    use KeyCode::{Char, Enter, Esc, F};
    let mut app = online(true);
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Waiting)],
    );
    app.take_requests();
    for code in [Char('2'), Enter, F(10), Char('d')] {
        key(&mut app, code);
    }
    assert_dialog_feedback(&mut app, "正在提交…", true);
    let request = app.take_requests().pop().unwrap();
    app.send_failed(request);
    assert_dialog_feedback(&mut app, "请求暂未发送，请重试", false);
    key(&mut app, Enter);
    assert_dialog_feedback(&mut app, "正在提交…", true);
    assert!(!cells(&render(&mut app, 80, 24)).contains("请求暂未发送"));
    let request = app.take_requests().pop().unwrap();
    app.send_failed(request);
    key(&mut app, Esc);
    assert!(!cells(&render(&mut app, 80, 24)).contains("请求暂未发送"));
}
