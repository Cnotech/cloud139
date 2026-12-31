use super::*;
use crate::protocol::LoginStatus;
use KeyCode::{Char, End, Enter, Esc, F, Up};

fn qr_request(app: &mut App) -> u64 {
    let requests = app.take_requests();
    let [Request::Login { id, token: None }] = requests.as_slice() else {
        panic!("应发起一次扫码请求");
    };
    *id
}

fn open() -> (App, u64) {
    let mut app = online(true);
    app.take_requests();
    for code in [Char('6'), End, Up, Enter] {
        key(&mut app, code);
    }
    let id = qr_request(&mut app);
    (app, id)
}

#[test]
fn initial_and_settings_login_hide_the_code_on_scan_or_direct_confirmation() {
    for scanned in [true, false] {
        let mut initial = App::new(true);
        initial.receive(connected(true, env!("CARGO_PKG_VERSION")));
        snapshot(&mut initial, 1, Account::Missing, vec![]);
        let first = qr_request(&mut initial);
        for (mut app, id) in [(initial, first), open()] {
            let update = |status| Event::Login { id, status };
            app.receive(update(LoginStatus::Qr(
                "https://localhost/simulation".into(),
            )));
            let waiting = cells(&render(&mut app, 80, 24));
            assert!(waiting.contains('█') && waiting.contains("等待扫码"));
            if scanned {
                app.receive(update(LoginStatus::Scanned));
                let text = cells(&render(&mut app, 80, 24));
                assert!(text.contains("已扫码，请在手机上确认"));
                assert!(!text.contains('█'));
            }
            app.receive(update(LoginStatus::Verifying));
            let text = cells(&render(&mut app, 100, 30));
            assert!(text.contains("正在验证登录信息"));
            assert!(!text.contains('█'));
            key(&mut app, Esc);
            app.receive(update(LoginStatus::Verified));
            assert!(matches!(
                app.take_requests().as_slice(),
                [Request::LoginCancel]
            ));
        }
    }
}

#[test]
fn refresh_switch_cancel_and_late_qr_are_isolated() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let (mut app, first) = open();
        assert!(cells(&render(&mut app, w, h)).contains("正在获取二维码"));
        let url = format!(
            "https://yun.139.com/w/#/qrcLogin?sID={}&dID={}&cType=9",
            "x".repeat(16),
            "a".repeat(32)
        );
        app.receive(Event::Login {
            id: first,
            status: LoginStatus::Qr(url),
        });
        let text = cells(&render(&mut app, w, h));
        for label in [
            "重新登录",
            "移动云盘App或微信",
            "等待扫码",
            "█",
            "Esc取消",
            "F8Token登录",
            "r刷新二维码",
        ] {
            assert!(text.contains(label), "缺少 {label}");
        }
        assert!(!text.contains("sID="));
        click(&mut app, Hit::Key(Char('r')));
        let second = qr_request(&mut app);
        assert_ne!(first, second);
        app.receive(Event::Login {
            id: first,
            status: LoginStatus::Scanned,
        });
        assert!(!cells(&render(&mut app, w, h)).contains("已扫码"));
        click(&mut app, Hit::Key(F(8)));
        assert!(matches!(
            app.take_requests().as_slice(),
            [Request::LoginCancel]
        ));
        app.receive(Event::Login {
            id: second,
            status: LoginStatus::Failed("过期".into()),
        });
        let text = cells(&render(&mut app, w, h));
        assert!(text.contains("F8扫码登录") && text.contains("F9登录") && !text.contains("过期"));
        key(&mut app, F(8));
        let third = qr_request(&mut app);
        key(&mut app, Esc);
        assert!(matches!(
            app.take_requests().as_slice(),
            [Request::LoginCancel]
        ));
        app.receive(Event::Login {
            id: third,
            status: LoginStatus::Verified,
        });
        assert!(app.take_requests().is_empty());
        assert!(app.ready() && app.dialogs.is_empty() && app.notice.is_none());
        assert_eq!(app.settings.index, 5);
        render(&mut app, w, h);
        click(&mut app, Hit::Row(5));
        qr_request(&mut app);
        app.receive(Event::Disconnected("断线".into()));
        assert!(app.dialogs.is_empty());
    }
}

#[test]
fn masked_token_retries_in_place_and_refreshes_once_after_account_change() {
    let (mut app, _) = open();
    key(&mut app, F(8));
    app.take_requests();
    key(&mut app, Enter);
    assert!(cells(&render(&mut app, 80, 24)).contains("请输入Token"));
    app.input(Input::Paste(" Basic sample\r\n".into()));
    key(&mut app, Char('r'));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("••••") && !text.contains("sample"));
    assert!(app.take_requests().is_empty());
    click(&mut app, Hit::Key(F(9)));
    key(&mut app, Enter);
    key(&mut app, F(9));
    let requests = app.take_requests();
    let [
        Request::Login {
            id,
            token: Some(token),
        },
    ] = requests.as_slice()
    else {
        panic!("应仅提交一次")
    };
    assert_eq!(token.0, "Basic sampler");
    assert!(!format!("{requests:?}").contains("sample"));
    feedback::assert_dialog_feedback(&mut app, "正在验证Token…", true);
    app.receive(Event::Login {
        id: *id,
        status: LoginStatus::Failed("验证失败".into()),
    });
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("验证失败") && text.contains("••••"));
    key(&mut app, Enter);
    let requests = app.take_requests();
    let [Request::Login { id, .. }] = requests.as_slice() else {
        panic!("应重试")
    };
    for _ in 0..2 {
        app.receive(Event::Login {
            id: *id,
            status: LoginStatus::Verified,
        });
    }
    feedback::assert_dialog_feedback(&mut app, "正在保存登录信息…", true);
    assert!(matches!(app.take_requests().as_slice(), [Request::SaveLogin(next)] if next == id));
    app.receive(Event::Login {
        id: *id,
        status: LoginStatus::Saved { changed: true },
    });
    snapshot(
        &mut app,
        2,
        Account::Invalid(crate::protocol::VERIFYING_ACCOUNT.into()),
        vec![],
    );
    assert!(cells(&render(&mut app, 80, 24)).contains("重新登录"));
    snapshot(&mut app, 3, Account::Ready, vec![]);
    assert!(app.dialogs.is_empty() && app.ready());
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Browse { .. }, Request::Quota]
    ));
    assert_eq!(
        cells(&render(&mut app, 80, 24))
            .matches("已重新登录")
            .count(),
        1
    );
}
