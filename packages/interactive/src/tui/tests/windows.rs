use super::*;
use crate::tui::windows_drop::WindowsDrop;
use std::time::{Duration, Instant};

#[test]
fn windows_drop_keeps_path_and_timeout_across_focus_and_motion() {
    let mut app = online(true);
    render(&mut app, 100, 30);
    app.take_requests();
    let mut input = WindowsDrop::default();
    let now = Instant::now();
    let path = r"C:\资料\文件.txt";
    for ch in path.chars() {
        input.input(
            &mut app,
            Input::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)),
            now,
        );
        if ch == ':' {
            input.input(&mut app, Input::FocusLost, now);
        }
    }
    input.input(&mut app, Input::FocusGained, now);
    let moved = Input::Mouse(MouseEvent {
        kind: MouseEventKind::Moved,
        column: 20,
        row: 5,
        modifiers: KeyModifiers::NONE,
    });
    input.input(&mut app, moved, now + Duration::from_millis(119));
    assert!(!input.flush(&mut app, now + Duration::from_millis(119)));
    assert!(app.take_requests().is_empty());
    assert!(app.notice.is_none());
    assert!(input.flush(&mut app, now + Duration::from_millis(120)));
    assert!(matches!(
        &app.take_requests()[..],
        [Request::Prepare(draft)] if draft.op == Operation::Upload
            && draft.sources.len() == 1 && draft.sources[0].path == path
    ));
    assert!(!input.flush(&mut app, now + Duration::from_secs(1)));
}

#[test]
fn windows_drag_text_isolated_from_file_shortcuts() {
    let now = Instant::now();
    let mut app = online(true);
    render(&mut app, 100, 30);
    app.take_requests();
    let mut input = WindowsDrop::default();
    let sample = r#""C:\资料\qrd u 文件.txt" "C:\资料\第二项.txt""#;
    // ConPTY 将未成组的拖入交付为一串普通按键。
    for ch in sample.chars() {
        input.input(
            &mut app,
            Input::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)),
            now,
        );
    }
    input.input(
        &mut app,
        Input::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        now,
    );
    assert!(app.quit.is_none());
    assert!(app.take_requests().is_empty());
    assert!(input.flush(&mut app, now + Duration::from_millis(121)));
    assert!(matches!(app.dialogs.as_slice(), [Dialog::Checking(_)]));
    assert!(matches!(
        &app.take_requests()[..],
        [Request::Prepare(draft)] if draft.op == Operation::Upload
            && draft.sources.len() == 2 && draft.target == "/"
    ));

    let mut remote = online(false);
    render(&mut remote, 100, 30);
    remote.take_requests();
    for ch in r"c:\资料\uq 文件.txt".chars() {
        input.input(
            &mut remote,
            Input::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)),
            now,
        );
    }
    assert!(input.flush(&mut remote, now + Duration::from_millis(121)));
    assert!(remote.dialogs.is_empty());
    assert!(remote.take_requests().is_empty());
    assert!(remote.quit.is_none());
    assert!(remote.notice.unwrap().text.contains("服务主机"));

    for ch in r#"c:相对路径 q  u"#.chars() {
        input.input(
            &mut app,
            Input::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)),
            now,
        );
    }
    key(&mut app, KeyCode::Esc);
    let mut unclear = online(true);
    render(&mut unclear, 100, 30);
    unclear.take_requests();
    for ch in "c:相对路径 q u".chars() {
        input.input(
            &mut unclear,
            Input::Key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)),
            now,
        );
    }
    assert!(input.flush(&mut unclear, now + Duration::from_millis(121)));
    assert!(unclear.dialogs.is_empty());
    assert!(unclear.take_requests().is_empty());
    assert!(unclear.quit.is_none());
    assert!(unclear.notice.unwrap().text.contains("无法识别"));
}
