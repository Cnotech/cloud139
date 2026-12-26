use super::*;
use std::time::{Duration, Instant};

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
        key(&mut app, KeyCode::Char('5'));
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
            click(&mut app, Hit::DialogButton(2));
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
fn copy_feedback_expires_inside_task_details_without_closing_them() {
    let mut app = online(true);
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Done)],
    );
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char('c'));
    assert_eq!(app.clipboard.take().as_deref(), Some("/旧工程目录"));
    app.copy_notice(super::super::app::NoticeKind::Error, "复制失败");
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("任务详情") && text.contains("复制失败") && text.contains("复制路径"),
        "{text}"
    );
    assert!(app.notice.is_none());
    assert!(app.expire_notice(Instant::now() + Duration::from_secs(6)));
    let text = cells(&render(&mut app, 80, 24));
    assert!(!text.contains("复制失败") && text.contains("复制路径"));
}
