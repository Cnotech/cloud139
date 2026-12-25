use super::*;

#[test]
fn windows_drag_text_isolated_from_file_shortcuts() {
    use crate::tui::windows_drop::WindowsDrop;
    use std::time::{Duration, Instant};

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
    assert!(
        matches!(app.dialogs.last(), Some(Dialog::Picker(picker)) if picker.selected.len() == 2)
    );
    assert!(matches!(
        &app.take_requests()[..],
        [Request::Browse {
            query: View::Local(_),
            ..
        }]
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
    assert!(remote.message.contains("服务主机"));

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
    assert!(unclear.message.contains("无法识别"));
}
