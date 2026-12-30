use super::*;
use crate::protocol::share::{Action, Detail, Node, Record, Reply};
use KeyCode::*;
use cloud139::share::CancelStatus;
fn setup() -> App {
    let mut a = online(true);
    let id = a.files.id;
    page(&mut a, id, 1, vec![item(1), item(2)], false);
    a.take_requests();
    a
}
fn request(a: &mut App) -> (u64, Action) {
    let mut r = a.take_requests();
    assert_eq!(r.len(), 1);
    let Request::Share { id, action } = r.remove(0) else {
        panic!()
    };
    (id, action)
}
#[test]
fn share_settings_confirmation_copy_and_repeat() {
    let mut a = setup();
    for k in [Char(' '), Down, Char(' '), F(10), Char('g')] {
        key(&mut a, k)
    }
    let s = cells(&render(&mut a, 80, 24));
    assert!(s.contains("长期有效") && s.contains("自动填充关闭"), "{s}");
    for k in [Down, Char('t'), F(9)] {
        key(&mut a, k)
    }
    let (id, r) = request(&mut a);
    assert!(matches!(r,Action::Check(ref items) if items.len()==2));
    a.receive(Event::Share {
        id,
        reply: Reply::Checked(vec![item(1), item(2)]),
    });
    key(&mut a, Char(' '));
    assert!(a.take_requests().is_empty());
    key(&mut a, Char('y'));
    key(&mut a, Char('y'));
    let (id, r) = request(&mut a);
    assert!(matches!(r,Action::Create{items,days:Some(7),auto:true} if items.len()==2));
    a.receive(Event::Share {
        id,
        reply: Reply::Detail(Detail {
            title: "2 项".into(),
            state: "7 天".into(),
            counts: String::new(),
            url: Some("demo".into()),
            code: Some("0123".into()),
            auto: Some(true),
        }),
    });
    key(&mut a, Char('p'));
    assert_eq!(a.clipboard.take().unwrap(), "demo 提取码：0123");
    assert!(a.take_requests().is_empty());
    key(&mut a, Esc);
    assert!(a.share.is_none());
}
#[test]
fn share_input_does_not_echo_and_ignores_late_reply() {
    let mut a = setup();
    key(&mut a, Char('o'));
    a.input(Input::Paste("https://caiyun.139.com/w/i/Sensitive".into()));
    assert!(!cells(&render(&mut a, 100, 30)).contains("Sensitive"));
    key(&mut a, Enter);
    let (id, r) = request(&mut a);
    assert!(!format!("{r:?}").contains("Sensitive"));
    a.receive(Event::Share {
        id,
        reply: Reply::Error {
            code: "share_code_required".into(),
            message: "需要码".into(),
        },
    });
    a.input(Input::Paste("0abc".into()));
    assert!(!cells(&render(&mut a, 80, 24)).contains("0abc"));
    key(&mut a, F(9));
    let (id, r) = request(&mut a);
    assert!(matches!(r,Action::Open{code:Some(s),..} if s=="0abc"));
    a.receive(Event::Share {
        id,
        reply: Reply::Folder {
            total: Some(1),
            title: "样本".into(),
            items: vec![Node {
                path: "/sub".into(),
                name: "sub".into(),
                folder: true,
                size: None,
            }],
        },
    });
    key(&mut a, Enter);
    let (id, r) = request(&mut a);
    assert!(matches!(r,Action::Open{path,..} if path=="/sub"));
    snapshot(&mut a, 2, Account::Ready, vec![]);
    a.receive(Event::Share {
        id,
        reply: Reply::Folder {
            items: vec![],
            title: "迟到".into(),
            total: Some(0),
        },
    });
    assert!(a.share.is_none());
}
#[test]
fn share_cancel_preserves_range_and_refreshes() {
    let mut a = setup();
    key(&mut a, Char('h'));
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: Reply::List {
            total: 2,
            records: ["A", "B"]
                .into_iter()
                .map(|id| Record {
                    id: id.into(),
                    name: "同名".into(),
                    state: "有效".into(),
                    counts: String::new(),
                })
                .collect(),
        },
    });
    for k in [Char(' '), Down, Delete, Char(' '), Char('y')] {
        key(&mut a, k)
    }
    let (id, r) = request(&mut a);
    assert!(matches!(r,Action::Cancel(ids) if ids==["A"]));
    a.receive(Event::Share {
        id,
        reply: Reply::Cancelled(vec![("A".into(), CancelStatus::Cancelled)]),
    });
    assert!(matches!(request(&mut a).1, Action::List(1)));
}

#[test]
fn interrupted_share_write_is_never_replayed() {
    let mut a = setup();
    for k in [F(10), Char('g'), F(9)] {
        key(&mut a, k);
    }
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: Reply::Checked(vec![item(1)]),
    });
    key(&mut a, Char('y'));
    assert!(matches!(request(&mut a).1, Action::Create { .. }));
    a.receive(Event::Disconnected("断线".into()));
    assert!(a.share.is_none());
    snapshot(&mut a, 1, Account::Ready, vec![]);
    assert!(
        a.notice
            .as_ref()
            .unwrap()
            .text
            .contains("分享操作结果未确认")
    );
    assert!(
        !a.take_requests()
            .iter()
            .any(|r| matches!(r, Request::Share { .. }))
    );
}

#[test]
fn partial_share_cancellation_keeps_each_outcome() {
    let mut a = setup();
    key(&mut a, Char('h'));
    let (id, _) = request(&mut a);
    let records = ["A", "B", "C"]
        .into_iter()
        .map(|id| Record {
            id: id.into(),
            name: "同名".into(),
            state: "有效".into(),
            counts: String::new(),
        })
        .collect();
    a.receive(Event::Share {
        id,
        reply: Reply::List { total: 3, records },
    });
    for k in [
        Char(' '),
        Down,
        Char(' '),
        Down,
        Char(' '),
        Delete,
        Char('y'),
    ] {
        key(&mut a, k)
    }
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: Reply::Cancelled(vec![
            ("A".into(), CancelStatus::Cancelled),
            ("B".into(), CancelStatus::Failed),
            ("C".into(), CancelStatus::Unconfirmed),
        ]),
    });
    let panel = a.share.as_ref().unwrap();
    assert_eq!(
        panel.report,
        [
            "已取消  同名  A",
            "取消失败  同名  B",
            "结果未确认  同名  C"
        ]
    );
    assert!(a.take_requests().is_empty());
    key(&mut a, Esc);
    assert!(matches!(request(&mut a).1, Action::List(1)));
}

#[test]
fn share_preview_wraps_long_paths_and_returns_to_the_top_for_details() {
    let mut a = setup();
    key(&mut a, F(10));
    key(&mut a, Char('g'));
    key(&mut a, F(9));
    let (id, _) = request(&mut a);
    let mut source = item(1);
    source.path = format!("/{}末尾", "长路径".repeat(240));
    a.receive(Event::Share {
        id,
        reply: Reply::Checked(vec![source]),
    });
    assert!(!cells(&render(&mut a, 80, 24)).contains("末尾"));
    key(&mut a, End);
    assert!(cells(&render(&mut a, 80, 24)).contains("末尾"));
    key(&mut a, Char('y'));
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: Reply::Detail(Detail {
            title: "已分享".into(),
            state: "长期有效".into(),
            counts: String::new(),
            url: Some("demo".into()),
            code: None,
            auto: Some(false),
        }),
    });
    assert_eq!(a.share.as_ref().unwrap().scroll, 0);
    assert!(cells(&render(&mut a, 80, 24)).contains("长期有效"));
}
