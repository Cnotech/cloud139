use super::layout::hit;
use super::*;
use crate::protocol::share::{Action, Detail, Record, Reply, Source};
use KeyCode::*;
use cloud139::share::CancelStatus;
use ratatui::style::Modifier;

fn sent_record(id: &str, name: &str) -> Record {
    Record {
        id: id.into(),
        name: name.into(),
        status: cloud139::share::Status::Active,
        created_at: Some(1_700_000_000),
        expires_at: None,
        permanent: Some(true),
    }
}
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
fn share_settings_submit_once_then_copy() {
    let mut a = setup();
    for k in [Char(' '), Down, Char(' '), F(10), Char('g')] {
        key(&mut a, k)
    }
    let s = cells(&render(&mut a, 80, 24));
    assert!(
        s.contains("创建分享链接")
            && s.contains("›有效期✓长期有效")
            && s.contains("[]无需提取码")
            && s.contains("F9创建链接"),
        "{s}"
    );
    for k in [Right, Down, Enter, F(9), F(9)] {
        key(&mut a, k)
    }
    let (id, r) = request(&mut a);
    assert!(matches!(r,Action::Check(ref items) if items.len()==2));
    let checking = cells(&render(&mut a, 80, 24));
    assert!(checking.contains("正在检查分享内容") && checking.contains("Esc取消"));
    assert!(!checking.contains("Enter切换") && !checking.contains("F9创建链接"));
    assert_eq!(a.hits.len(), 1);
    assert_eq!(a.hits[0].1, Hit::Key(Esc));
    a.receive(Event::Share {
        id,
        reply: Reply::Checked(vec![item(1), item(2)]),
    });
    let submitting = cells(&render(&mut a, 80, 24));
    assert_eq!(submitting.matches("正在提交").count(), 1);
    assert!(!submitting.contains("Esc取消") && !submitting.contains("Enter切换"));
    assert!(a.hits.is_empty());
    key(&mut a, F(9));
    key(&mut a, Esc);
    let (id, r) = request(&mut a);
    assert!(matches!(r,Action::Create{items,days:Some(7),no_code:true} if items.len()==2));
    a.receive(Event::Share {
        id,
        reply: Reply::Detail(Detail {
            source: Source::Created {
                id: "first".into(),
                count: 2,
                days: Some(7),
                expires_at: None,
            },
            url: Some("demo".into()),
            code: Some("0123".into()),
            no_code: Some(true),
        }),
    });
    let text = cells(&render(&mut a, 80, 24));
    assert!(text.contains("提取方式无需提取码") && text.contains("c复制链接"));
    assert!(!text.contains("正在提交") && !text.contains("正在检查分享内容"));
    for hidden in ["Del删除分享", "0123", "复制链接及提取码"] {
        assert!(!text.contains(hidden), "{text}");
    }
    key(&mut a, Delete);
    key(&mut a, Char('p'));
    assert!(a.clipboard.is_none());
    key(&mut a, Char('c'));
    assert_eq!(a.clipboard.take().unwrap(), "demo");
    a.copy_notice(super::super::app::NoticeKind::Success, "");
    let text = cells(&render(&mut a, 80, 24));
    assert!(text.contains("✓已复制链接") && !text.contains("及提取码"));
    assert!(a.take_requests().is_empty());
    key(&mut a, Esc);
    assert!(a.share.is_none());
}
#[test]
fn share_fields_only_show_the_caret_while_editing() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut a = setup();
        a.color = true;
        key(&mut a, Char('o'));
        for (value, visible) in [
            ("https://caiyun.139.com/w/i/Sensitive", true),
            ("0abc", false),
        ] {
            a.input(Input::Paste(value.into()));
            let field = render(&mut a, w, h);
            assert!(field.backend().cursor_visible());
            assert_eq!(cells(&field).contains(value), visible);
            let input = hit(&a, Hit::Input);
            let caret = field.backend().cursor_position();
            for code in [Tab, Tab] {
                key(&mut a, code);
                let buttons = render(&mut a, w, h);
                assert!(!buttons.backend().cursor_visible());
                assert_eq!(cells(&buttons).contains(value), visible);
                assert!(!cells(&buttons).contains('▏'));
                assert_eq!(
                    buttons.backend().buffer()[(input.x, input.y)].bg,
                    Color::Rgb(32, 32, 32)
                );
            }
            key(&mut a, Tab);
            assert!(render(&mut a, w, h).backend().cursor_visible());
            key(&mut a, BackTab);
            assert_eq!(a.share.as_ref().unwrap().focus, Some(1));
            render(&mut a, w, h);
            click(&mut a, Hit::Input);
            assert_eq!(render(&mut a, w, h).backend().cursor_position(), caret);
            key(&mut a, Enter);
            let (id, _) = request(&mut a);
            assert!(!render(&mut a, w, h).backend().cursor_visible());
            a.receive(Event::Share {
                id,
                reply: Reply::Error {
                    code: "share_code_required".into(),
                    message: "需要提取码".into(),
                },
            });
        }
    }
}

#[test]
fn share_progress_and_errors_are_shown_once() {
    let mut a = setup();
    key(&mut a, Char('o'));
    a.input(Input::Paste("https://caiyun.139.com/w/i/Example".into()));
    for code in ["failed", "share_expired"] {
        key(&mut a, F(9));
        let (id, _) = request(&mut a);
        feedback::assert_dialog_feedback(&mut a, "正在读取…", true);
        a.receive(Event::Share {
            id,
            reply: Reply::Error {
                code: code.into(),
                message: "无法访问分享".into(),
            },
        });
        if code == "failed" {
            feedback::assert_dialog_feedback(&mut a, "无法访问分享", false);
        } else {
            let text = cells(&render(&mut a, 80, 24));
            assert!(text.contains("分享结果"));
            assert_eq!(text.matches("无法访问分享").count(), 1);
        }
    }
}

#[test]
fn share_input_shows_pasted_text_including_embedded_code() {
    let mut a = setup();
    key(&mut a, Char('o'));
    let text = "分享 https://caiyun.139.com/w/i/Demo 提取码：0abc";
    a.input(Input::Paste(text.into()));
    let field = render(&mut a, 80, 24);
    assert!(cells(&field).contains(&text.replace(' ', "")));
    let input = hit(&a, Hit::Input);
    assert_eq!(
        field.backend().cursor_position().x,
        input.x + 1 + unicode_width::UnicodeWidthStr::width(text) as u16
    );
}

#[test]
fn share_input_redacts_debug_output_and_ignores_late_reply() {
    let mut a = setup();
    key(&mut a, Char('o'));
    a.input(Input::Paste("https://caiyun.139.com/w/i/Sensitive".into()));
    assert!(cells(&render(&mut a, 100, 30)).contains("Sensitive"));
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
            permanent: None,
            expires_at: None,
            total: Some(1),
            title: "样本".into(),
            items: vec![crate::protocol::Item {
                path: "/sub".into(),
                name: "sub".into(),
                dir: true,
                ..Default::default()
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
            permanent: None,
            expires_at: None,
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
    key(&mut a, Char('5'));
    key(&mut a, Enter);
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: Reply::List {
            total: 2,
            records: ["A", "B"]
                .into_iter()
                .map(|id| sent_record(id, "同名"))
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
    key(&mut a, Char('5'));
    key(&mut a, Enter);
    let (id, _) = request(&mut a);
    let records = ["A", "B", "C"]
        .into_iter()
        .map(|id| sent_record(id, "同名"))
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
    a.share.as_mut().unwrap().sources[0].path = format!("/{}末尾", "长路径".repeat(240));
    assert!(!cells(&render(&mut a, 80, 24)).contains("末尾"));
    key(&mut a, End);
    assert!(cells(&render(&mut a, 80, 24)).contains("末尾"));
    key(&mut a, F(9));
    let (id, Action::Check(items)) = request(&mut a) else {
        panic!()
    };
    a.receive(Event::Share {
        id,
        reply: Reply::Checked(items),
    });
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: Reply::Detail(Detail {
            source: Source::Created {
                id: "second".into(),
                count: 1,
                days: None,
                expires_at: None,
            },
            url: Some("demo".into()),
            code: None,
            no_code: Some(false),
        }),
    });
    assert_eq!(a.share.as_ref().unwrap().scroll, 0);
    let text = cells(&render(&mut a, 80, 24));
    assert!(
        text.contains("长期有效")
            && text.contains("c复制链接")
            && !text.contains("复制链接及提取码")
            && text.contains("提取方式需要提取码")
            && text.contains("未获取到提取码")
    );
    key(&mut a, Char('c'));
    assert_eq!(a.clipboard.take().as_deref(), Some("demo"));
}

fn load_sent(a: &mut App) {
    let (id, action) = request(a);
    assert!(matches!(action, Action::List(1)));
    let records = ["A", "B"]
        .into_iter()
        .map(|id| sent_record(id, &format!("样本{id}")))
        .collect();
    a.receive(Event::Share {
        id,
        reply: Reply::List { records, total: 2 },
    });
}

#[test]
fn more_card_highlights_only_while_focused_and_respects_display_settings() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        for color in [true, false] {
            for emoji in [true, false] {
                let mut a = setup();
                a.color = color;
                a.emoji = emoji;
                key(&mut a, Char('5'));
                for direction in [Up, Down] {
                    key(&mut a, Tab);
                    let idle = render(&mut a, w, h);
                    let card = hit(&a, Hit::Key(Enter));
                    assert_eq!(card.height, 5);
                    let corner = (card.x, card.y);
                    let old = &idle.backend().buffer()[corner];
                    assert_eq!(old.symbol(), "╭");
                    key(&mut a, direction);
                    let active = render(&mut a, w, h);
                    let buffer = active.backend().buffer();
                    assert_eq!(hit(&a, Hit::Key(Enter)), card);
                    if color {
                        let arrow = (card.right() - 4, card.y + 2);
                        assert_eq!(old.fg, Color::Rgb(104, 104, 104));
                        assert_eq!(idle.backend().buffer()[arrow].fg, Color::Rgb(162, 162, 162));
                        assert_eq!(buffer[corner].fg, Color::Rgb(250, 250, 250));
                        assert_eq!(buffer[arrow].fg, buffer[corner].fg);
                    } else {
                        assert_eq!(buffer[corner].symbol(), "┏");
                    }
                    let x = card.x + 3;
                    let y = card.y + 2;
                    assert_eq!(buffer[(x, y)].symbol(), if emoji { "🔗" } else { "分" });
                    assert_eq!(cells(&active).contains("🔗"), emoji);
                    assert!(a.tools.is_none() && a.take_requests().is_empty());
                }
                click(&mut a, Hit::Key(Enter));
                assert_eq!(a.page, Page::Shares);
                load_sent(&mut a);
            }
        }
    }
}

#[test]
fn more_focus_and_numbered_pages_do_not_change_file_selection() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut a = setup();
        key(&mut a, Char('h'));
        assert!(a.page == Page::Files && a.take_requests().is_empty());
        key(&mut a, Char(' '));
        render(&mut a, w, h);
        key(&mut a, Char('5'));
        assert!(!a.nav && a.page == Page::More && a.take_requests().is_empty());
        let text = cells(&render(&mut a, w, h));
        assert_eq!(text.matches("分享管理").count(), 1);
        assert!(
            text.contains("分享管理›") && text.contains("Enter进入"),
            "{text}"
        );
        key(&mut a, Char('?'));
        let help = cells(&render(&mut a, w, h));
        assert!(help.contains("进入分享管理") && !help.contains("PgUp"));
        key(&mut a, Esc);
        key(&mut a, Left);
        let text = cells(&render(&mut a, w, h));
        assert!(!text.contains("更多▸") && !text.contains("更多▾"));
        let top = hit(&a, Hit::Nav(Page::Trash));
        let more = hit(&a, Hit::Nav(Page::More));
        let last = hit(&a, Hit::Nav(Page::Settings));
        assert_eq!(more.y - top.y, last.y - more.y);
        assert!(!a.hits.iter().any(|(_, h)| *h == Hit::Nav(Page::Shares)));
        click(&mut a, Hit::Nav(Page::More));
        assert!(!a.nav && a.page == Page::More && a.take_requests().is_empty());
        render(&mut a, w, h);
        click(&mut a, Hit::Key(Enter));
        assert!(!a.nav && a.page == Page::Shares);
        load_sent(&mut a);
        let text = cells(&render(&mut a, w, h));
        assert!(
            text.contains("分享管理") && text.contains("长期有效") && !text.contains("浏览"),
            "{text}"
        );
        assert!(text.contains("o打开分享链接"), "{text}");
        assert!(!text.contains("Esc返回"), "{text}");
        assert_eq!(
            hit(&a, Hit::Row(1)).y - hit(&a, Hit::Row(0)).y,
            if h >= 30 { 2 } else { 1 }
        );
        key(&mut a, Char(' '));
        assert!(cells(&render(&mut a, w, h)).contains("Esc清除选择"));
        key(&mut a, Esc);
        assert!(a.page == Page::Shares && a.share.as_ref().unwrap().selected.is_empty());
        key(&mut a, Esc);
        assert!(a.page == Page::More && a.share.is_none() && a.take_requests().is_empty());
        key(&mut a, Char('6'));
        assert!(a.page == Page::Settings && a.share.is_none());
        key(&mut a, Char('1'));
        assert_eq!(a.files.checked.len(), 1);
    }
}

#[test]
fn share_link_opens_directly_or_asks_for_code_and_preserves_list() {
    let mut a = setup();
    key(&mut a, Char('5'));
    key(&mut a, Enter);
    load_sent(&mut a);
    render(&mut a, 80, 24);
    click(&mut a, Hit::Check(1));
    for needed in [false, true] {
        key(&mut a, Char('o'));
        let text = cells(&render(&mut a, 80, 24));
        assert!(text.contains("打开分享链接") && !text.contains("四位提取码"));
        a.input(Input::Paste("https://caiyun.139.com/w/i/Example".into()));
        key(&mut a, F(9));
        let (mut id, action) = request(&mut a);
        assert!(matches!(action, Action::Open { code: None, .. }));
        if needed {
            for reason in ["share_code_required", "share_code_invalid"] {
                a.receive(Event::Share {
                    id,
                    reply: Reply::Error {
                        code: reason.into(),
                        message: "请提取".into(),
                    },
                });
                assert!(cells(&render(&mut a, 80, 24)).contains("输入四位提取码"));
                for c in "56h1".chars() {
                    key(&mut a, Char(c));
                }
                key(&mut a, Enter);
                let (next, action) = request(&mut a);
                assert!(matches!(action,Action::Open{code:Some(x),..} if x=="56h1"));
                id = next;
            }
        }
        a.receive(Event::Share {
            id,
            reply: Reply::Folder {
                permanent: None,
                expires_at: None,
                title: "示例".into(),
                items: vec![],
                total: Some(0),
            },
        });
        assert!(cells(&render(&mut a, 80, 24)).contains("查看分享"));
        key(&mut a, Esc);
        let p = a.share.as_ref().unwrap();
        assert!(!p.modal() && p.input.is_empty() && p.code.is_empty());
        assert!(p.selected.contains("B") && p.sent.index == 1);
        assert!(a.take_requests().is_empty());
    }
}

#[test]
fn leaving_sent_page_discards_late_response() {
    let mut a = setup();
    key(&mut a, Char('5'));
    key(&mut a, Enter);
    let (id, _) = request(&mut a);
    key(&mut a, Char('1'));
    render(&mut a, 120, 36);
    click(&mut a, Hit::Nav(Page::More));
    key(&mut a, Enter);
    a.receive(Event::Share {
        id,
        reply: Reply::Error {
            code: "stale".into(),
            message: "旧回执".into(),
        },
    });
    load_sent(&mut a);
    assert!(!cells(&render(&mut a, 100, 30)).contains("旧回执"));
}

#[test]
fn narrow_nav_close_and_cancelled_read_do_not_fake_an_empty_list() {
    let mut a = setup();
    for k in [Char('5'), Enter, Left] {
        key(&mut a, k);
    }
    render(&mut a, 80, 24);
    click(&mut a, Hit::Key(Esc));
    assert!(!a.nav && a.page == Page::Shares);
    let (id, _) = request(&mut a);
    key(&mut a, Esc);
    a.receive(Event::Share {
        id,
        reply: Reply::List {
            records: vec![],
            total: 0,
        },
    });
    let text = cells(&render(&mut a, 80, 24));
    assert!(text.contains("已取消读取") && !text.contains("暂无发出的分享"));
    key(&mut a, F(5));
    load_sent(&mut a);
}

#[test]
fn pending_sent_list_does_not_block_open_or_consume_its_reply() {
    let mut a = setup();
    key(&mut a, Char('5'));
    key(&mut a, Enter);
    let (list_id, _) = request(&mut a);
    key(&mut a, Char('o'));
    a.input(Input::Paste("https://caiyun.139.com/w/i/Example".into()));
    key(&mut a, Enter);
    let (open_id, _) = request(&mut a);
    let records = (0..20)
        .map(|i| sent_record(&i.to_string(), &format!("记录{i}")))
        .collect();
    a.receive(Event::Share {
        id: list_id,
        reply: Reply::List { records, total: 20 },
    });
    a.receive(Event::Share {
        id: open_id,
        reply: Reply::Folder {
            permanent: None,
            expires_at: None,
            title: "示例".into(),
            items: vec![],
            total: Some(0),
        },
    });
    assert!(cells(&render(&mut a, 80, 24)).contains("查看分享"));
    key(&mut a, Esc);
    key(&mut a, PageDown);
    assert_eq!(a.share.as_ref().unwrap().sent.index, 10);
    key(&mut a, PageUp);
    assert_eq!(a.share.as_ref().unwrap().sent.index, 0);
    assert!(a.take_requests().is_empty());
}

#[test]
fn file_menu_mouse_creation_targets_checked_items_and_keeps_settings() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut a = setup();
        for k in [Char(' '), Down, Char(' '), F(10)] {
            key(&mut a, k)
        }
        render(&mut a, w, h);
        click(&mut a, Hit::DialogButton(1));
        let s = cells(&render(&mut a, w, h));
        assert!(
            s.contains("将分享2个文件")
                && s.contains("合并为1条链接")
                && s.contains("长期有效")
                && s.contains("7天")
                && s.contains("1天")
        );
        click(&mut a, Hit::ShareExpiry(2));
        click(&mut a, Hit::Key(Char('t')));
        let s = cells(&render(&mut a, w, h));
        assert!(s.contains("✓1天") && s.contains("[✓]无需提取码"), "{s}");
        assert!(s.contains("我的文件1.txt") && s.contains("我的文件2.txt"));
        assert!(!s.contains("下一步") && !s.contains("确认生成链接"));
        click(&mut a, Hit::Key(F(9)));
        let (id, check) = request(&mut a);
        assert!(matches!(check,Action::Check(items) if items.len()==2));
        key(&mut a, Esc);
        a.receive(Event::Share {
            id,
            reply: Reply::Checked(vec![item(1), item(2)]),
        });
        let s = cells(&render(&mut a, w, h));
        assert!(s.contains("✓1天") && s.contains("[✓]无需提取码"));
        assert!(!s.contains("正在检查分享内容") && !s.contains("正在提交"));
        key(&mut a, Esc);
        assert!(a.share.is_none() && a.files.checked.len() == 2 && a.take_requests().is_empty());
    }
}

#[test]
fn creation_feedback_stays_above_the_action_divider() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut a = setup();
        for k in [F(10), Char('g'), Char('t')] {
            key(&mut a, k);
        }
        if w == 80 {
            a.share.as_mut().unwrap().sources = (1..=32).map(item).collect();
            render(&mut a, w, h);
            key(&mut a, PageDown);
        }
        render(&mut a, w, h);
        let cancel = hit(&a, Hit::Key(Esc));
        let option = hit(&a, Hit::Key(Char('t')));
        let status_y = cancel.y - 3;
        assert_eq!(status_y, option.y + 2);
        let scroll = a.share.as_ref().unwrap().scroll;
        let check = |a: &mut App, message: &str| {
            let frame = render(a, w, h);
            let text = cells(&frame);
            let buffer = frame.backend().buffer();
            for prompt in ["正在检查分享内容…", "正在提交…", "来源已变化", "创建失败"]
            {
                assert_eq!(
                    text.matches(prompt).count(),
                    usize::from(message == prompt),
                    "{text}"
                );
            }
            assert!(
                text.lines().nth(status_y.into()).unwrap().contains(message),
                "{text}"
            );
            assert!(message.starts_with(buffer[(cancel.x, status_y)].symbol()));
            assert_eq!(buffer[(cancel.x, status_y + 1)].symbol(), "─");
            assert_eq!(buffer[(option.x, option.y)].symbol(), "[");
            assert_eq!(a.share.as_ref().unwrap().scroll, scroll);
        };

        key(&mut a, F(9));
        let (id, _) = request(&mut a);
        a.receive(Event::Share {
            id,
            reply: Reply::Error {
                code: "changed".into(),
                message: "来源已变化".into(),
            },
        });
        check(&mut a, "来源已变化");
        key(&mut a, F(9));
        let (id, Action::Check(items)) = request(&mut a) else {
            panic!()
        };
        check(&mut a, "正在检查分享内容…");
        assert_eq!(a.hits, [(cancel, Hit::Key(Esc))]);
        a.receive(Event::Share {
            id,
            reply: Reply::Checked(items),
        });
        let (id, Action::Create { .. }) = request(&mut a) else {
            panic!()
        };
        check(&mut a, "正在提交…");
        assert!(a.hits.is_empty());
        a.receive(Event::Share {
            id,
            reply: Reply::Error {
                code: "failed".into(),
                message: "创建失败".into(),
            },
        });
        check(&mut a, "创建失败");
        assert_eq!(hit(&a, Hit::Key(Esc)), cancel);
        assert_eq!(hit(&a, Hit::Key(Char('t'))), option);
    }
}

#[test]
fn failed_check_keeps_settings_and_retry_creates_automatically() {
    let mut a = setup();
    for k in [F(10), Char('g'), Left, Char('t'), BackTab, Enter] {
        key(&mut a, k);
    }
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: Reply::Error {
            code: "changed".into(),
            message: "来源已变化".into(),
        },
    });
    let text = cells(&render(&mut a, 80, 24));
    assert!(text.contains("来源已变化") && text.contains("✓1天") && text.contains("[✓]无需提取码"));
    assert!(a.take_requests().is_empty());
    assert_eq!(a.share.as_ref().unwrap().focus, Some(1));
    key(&mut a, Enter);
    let (id, Action::Check(items)) = request(&mut a) else {
        panic!()
    };
    a.receive(Event::Share {
        id,
        reply: Reply::Checked(items.clone()),
    });
    a.receive(Event::Share {
        id,
        reply: Reply::Checked(items),
    });
    assert!(matches!(
        request(&mut a).1,
        Action::Create {
            days: Some(1),
            no_code: true,
            ..
        }
    ));
}

#[test]
fn detail_deletes_only_opened_share_and_cancel_returns_to_detail() {
    for (w, h, no_code, method) in [
        (80, 24, Some(false), "提取方式需要提取码"),
        (100, 30, None, "提取方式未知"),
        (120, 36, Some(false), "提取方式需要提取码"),
    ] {
        let mut a = setup();
        key(&mut a, Char('5'));
        key(&mut a, Enter);
        load_sent(&mut a);
        let text = cells(&render(&mut a, w, h));
        assert!(!text.contains("Del") && !a.toolbar().iter().any(|(k, _)| *k == Delete));
        key(&mut a, Char('?'));
        let help = cells(&render(&mut a, w, h));
        assert!(help.contains("Del") && help.contains("删除分享"), "{help}");
        for k in [Esc, Char(' '), Down, Enter] {
            key(&mut a, k);
        }
        let (id, action) = request(&mut a);
        assert!(matches!(action, Action::Detail(ref id) if id == "B"));
        a.receive(Event::Share {
            id,
            reply: Reply::Detail(Detail {
                source: Source::Sent {
                    record: sent_record("B", "样本B"),
                    views: Some(0),
                    downloads: Some(3),
                    saves: Some(1),
                },
                url: Some("demo".into()),
                code: Some("0123".into()),
                no_code,
            }),
        });
        let s = cells(&render(&mut a, w, h));
        assert!(
            s.contains(method)
                && s.contains("c复制链接及提取码Del删除分享")
                && s.matches("复制链接").count() == 1,
            "{s}"
        );
        let close = hit(&a, Hit::Key(Esc));
        let copy = hit(&a, Hit::Key(Char('c')));
        let del = hit(&a, Hit::Key(Delete));
        assert!(close.right() < copy.x && copy.right() < del.x);
        a.color = true;
        for (key_code, focused) in [(Tab, close), (Right, copy), (Right, del)] {
            key(&mut a, key_code);
            let screen = render(&mut a, w, h);
            for button in [close, copy, del] {
                let cell = &screen.backend().buffer()[(button.x, button.y)];
                if button == focused {
                    assert_eq!(cell.bg, Color::Rgb(250, 250, 250));
                    assert_eq!(cell.fg, Color::Rgb(23, 23, 23));
                    assert!(cell.modifier.contains(Modifier::BOLD));
                } else {
                    assert_eq!(cell.bg, Color::Rgb(32, 32, 32));
                    if button == del {
                        let label = (del.x..del.right())
                            .map(|x| &screen.backend().buffer()[(x, del.y)])
                            .find(|cell| cell.symbol() == "删")
                            .unwrap();
                        assert_eq!(label.fg, Color::Rgb(230, 161, 148));
                    }
                }
            }
        }
        a.color = false;
        let mono = render(&mut a, w, h);
        let cell = &mono.backend().buffer()[(del.x, del.y)];
        assert!(cell.modifier.contains(Modifier::REVERSED));
        assert_eq!((cell.fg, cell.bg), (Color::Reset, Color::Reset));
        click(&mut a, Hit::Key(Char('c')));
        assert_eq!(a.clipboard.take().as_deref(), Some("demo 提取码：0123"));
        a.copy_notice(super::super::app::NoticeKind::Error, "复制失败");
        assert!(cells(&render(&mut a, w, h)).contains("×复制失败"));
        key(&mut a, Char('c'));
        assert_eq!(a.clipboard.take().as_deref(), Some("demo 提取码：0123"));
        a.copy_notice(super::super::app::NoticeKind::Success, "");
        assert!(cells(&render(&mut a, w, h)).contains("✓已复制链接及提取码"));
        click(&mut a, Hit::Key(Delete));
        assert!(cells(&render(&mut a, w, h)).contains("确认删除分享"));
        assert!(a.take_requests().is_empty());
        key(&mut a, Enter);
        assert!(cells(&render(&mut a, w, h)).contains("分享详情"));
        assert!(a.share.as_ref().unwrap().selected.contains("A"));
        for k in [Delete, Char('y')] {
            key(&mut a, k);
        }
        let (id, action) = request(&mut a);
        assert!(matches!(action, Action::Cancel(ids) if ids == ["B"]));
        a.receive(Event::Share {
            id,
            reply: Reply::Error {
                code: "failed".into(),
                message: "删除失败".into(),
            },
        });
        let s = cells(&render(&mut a, w, h));
        assert!(s.contains("分享详情") && s.contains("删除失败"));
        for k in [Delete, Char('y'), Char('y')] {
            key(&mut a, k);
        }
        let (id, action) = request(&mut a);
        assert!(matches!(action, Action::Cancel(ids) if ids == ["B"]));
        a.receive(Event::Share {
            id,
            reply: Reply::Cancelled(vec![("B".into(), CancelStatus::Cancelled)]),
        });
        load_sent(&mut a);
        assert!(!a.share.as_ref().unwrap().modal());
        key(&mut a, Delete);
        key(&mut a, Esc);
        assert!(!a.share.as_ref().unwrap().modal());
    }
}

#[test]
fn modified_or_repeated_keys_cannot_create_or_delete_shares() {
    fn reject_submission(a: &mut App, shortcut: KeyCode) {
        for code in [shortcut, Enter] {
            for modifiers in [
                KeyModifiers::CONTROL,
                KeyModifiers::ALT,
                KeyModifiers::SHIFT,
            ] {
                a.input(Input::Key(KeyEvent::new(code, modifiers)));
            }
            let mut repeat = KeyEvent::new(code, KeyModifiers::NONE);
            repeat.kind = crossterm::event::KeyEventKind::Repeat;
            a.input(Input::Key(repeat));
        }
        a.input(Input::Paste("y".into()));
        assert!(a.take_requests().is_empty());
    }
    let mut a = setup();
    key(&mut a, F(10));
    key(&mut a, Char('g'));
    a.input(Input::Key(KeyEvent::new(BackTab, KeyModifiers::SHIFT)));
    key(&mut a, Left);
    key(&mut a, Right);
    assert_eq!(a.share.as_ref().unwrap().expiry, 0);
    assert_eq!(a.share.as_ref().unwrap().focus, Some(1));
    reject_submission(&mut a, F(9));
    key(&mut a, Enter);
    assert!(matches!(request(&mut a).1, Action::Check(_)));
    let mut a = setup();
    key(&mut a, Char('5'));
    key(&mut a, Enter);
    load_sent(&mut a);
    key(&mut a, Delete);
    key(&mut a, Tab);
    reject_submission(&mut a, Char('y'));
    key(&mut a, Enter);
    assert!(matches!(request(&mut a).1, Action::Cancel(_)));
}

#[test]
fn moving_across_more_updates_the_panel_before_enter() {
    let mut a = setup();
    render(&mut a, 120, 36);
    for k in [Char('6'), Left, Up] {
        key(&mut a, k);
    }
    let text = cells(&render(&mut a, 120, 36));
    assert!(text.contains("分享管理") && text.contains("↑↓切页→/Enter聚焦内容"));
    assert!(a.nav && a.page == Page::More && a.take_requests().is_empty());
    key(&mut a, Right);
    assert!(!a.nav && a.page == Page::More && a.take_requests().is_empty());
    key(&mut a, Enter);
    assert!(cells(&render(&mut a, 120, 36)).contains("正在读取"));
    load_sent(&mut a);
    key(&mut a, Left);
    let frame = render(&mut a, 120, 36);
    let row = hit(&a, Hit::Nav(Page::More));
    assert_eq!(frame.backend().buffer()[(row.x, row.y)].symbol(), "›");
    key(&mut a, Enter);
    assert!(cells(&render(&mut a, 120, 36)).contains("样本A"));
    assert!(a.take_requests().is_empty() && !a.nav);
    key(&mut a, Char('5'));
    assert!(a.page == Page::More && a.share.is_none() && a.take_requests().is_empty());
}

#[test]
fn shares_use_file_rows_and_adapt_columns_without_losing_focus() {
    let mut a = setup();
    a.emoji = true;
    for k in [Char('5'), Enter] {
        key(&mut a, k);
    }
    load_sent(&mut a);
    let panel = a.share.as_mut().unwrap();
    panel.records[0].name = "报告.PDF".into();
    panel.records[1].name = "图片.jpg".into();
    key(&mut a, Char(' '));
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let text = cells(&render(&mut a, w, h));
        assert!(
            text.contains("名称创建时间(UTC+8)有效期状态")
                && text.contains("[x]📕报告.PDF")
                && text.contains("📷图片.jpg"),
            "{text}"
        );
        assert!(!text.contains("浏览") && !text.contains("转存"));
        assert_eq!(hit(&a, Hit::Row(0)).y, if h >= 30 { 5 } else { 4 });
    }
    a.emoji = false;
    a.share.as_mut().unwrap().records[0].name = "资料".repeat(8);
    let text = cells(&render(&mut a, 100, 30));
    assert!(
        !text.contains("创建时间") && text.contains("有效期") && !text.contains("📷"),
        "{text}"
    );
    a.share.as_mut().unwrap().records[0].name = format!("{}末尾", "资料".repeat(28));
    let text = cells(&render(&mut a, 80, 24));
    assert!(
        !text.contains("有效期") && text.contains("末尾") && text.contains("状态"),
        "{text}"
    );
    assert!(hit(&a, Hit::Row(1)).y > hit(&a, Hit::Row(0)).y + 1);
    click(&mut a, Hit::Check(1));
    assert_eq!(a.share.as_ref().unwrap().selected.len(), 2);
}

#[test]
fn expired_and_invalid_shares_hide_secrets_and_keep_statistics() {
    use cloud139::share::Status;
    for (status, label) in [(Status::Active, "已过期"), (Status::Invalid, "已失效")] {
        let mut a = setup();
        for k in [Char('5'), Enter] {
            key(&mut a, k);
        }
        load_sent(&mut a);
        key(&mut a, Enter);
        let (id, _) = request(&mut a);
        let mut record = sent_record("A", "测试.pdf");
        record.status = status;
        record.permanent = Some(false);
        record.expires_at = Some(1_700_086_400);
        a.receive(Event::Share {
            id,
            reply: Reply::Detail(Detail {
                source: Source::Sent {
                    record,
                    views: Some(0),
                    downloads: None,
                    saves: Some(2),
                },
                url: Some("secret".into()),
                code: Some("ABCD".into()),
                no_code: Some(true),
            }),
        });
        let text = cells(&render(&mut a, 80, 24));
        assert!(
            text.contains(label)
                && text.contains("原链接不可用")
                && text.contains("浏览0转存2")
                && text.contains("Del删除分享"),
            "{text}"
        );
        for hidden in ["secret", "ABCD", "复制链接", "提取方式", "下载0"] {
            assert!(!text.contains(hidden));
        }
        key(&mut a, Char('c'));
        assert!(a.clipboard.is_none());
    }
}

#[test]
fn long_share_detail_scrolls_and_preserves_buttons_until_expiry() {
    let mut a = setup();
    for k in [Char('5'), Enter] {
        key(&mut a, k);
    }
    load_sent(&mut a);
    key(&mut a, Enter);
    let (id, _) = request(&mut a);
    let mut record = sent_record("A", "长链接.zip");
    let now = chrono::Utc::now().timestamp();
    record.created_at = Some(now - 3700);
    record.expires_at = Some(now + 7300);
    record.permanent = Some(false);
    let url = format!("https://example.invalid/{}end", "a".repeat(800));
    a.receive(Event::Share {
        id,
        reply: Reply::Detail(Detail {
            source: Source::Sent {
                record,
                views: None,
                downloads: None,
                saves: None,
            },
            url: Some(url.clone()),
            code: None,
            no_code: None,
        }),
    });
    let text = cells(&render(&mut a, 80, 24));
    assert!(
        text.contains("1小时前（") && text.contains("剩余2小时（") && text.contains("UTC+8）"),
        "{text}"
    );
    assert!(!text.contains("访问统计") && !text.contains("提取码"));
    let copy = hit(&a, Hit::Key(Char('c')));
    key(&mut a, End);
    let text = cells(&render(&mut a, 80, 24));
    assert!(
        text.contains("end") && text.contains("提取方式未知"),
        "{text}"
    );
    assert_eq!(hit(&a, Hit::Key(Char('c'))), copy);
    for k in [Tab, Right, Enter] {
        key(&mut a, k);
    }
    assert_eq!(a.clipboard.take(), Some(url));
    a.share.as_mut().unwrap().expire_detail(now + 7300);
    key(&mut a, Enter);
    assert!(a.clipboard.is_none() && a.take_requests().is_empty());
    let text = cells(&render(&mut a, 80, 24));
    assert!(!text.contains("复制链接") && !text.contains("确认删除分享"));
}

#[test]
fn creation_form_distinguishes_focus_selection_and_buttons() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut a = setup();
        key(&mut a, F(10));
        key(&mut a, Char('g'));
        a.share.as_mut().unwrap().sources[0].dir = true;
        let frame = render(&mut a, w, h);
        let text = cells(&frame);
        assert!(text.contains("将分享1个目录及其全部子项") && text.contains("📁/我的文件1.txt"));
        assert!(!text.contains("合并为") && !text.contains("PgUp"));
        let cancel = hit(&a, Hit::Key(Esc));
        let create = hit(&a, Hit::Key(F(9)));
        assert_eq!(cancel.y, create.y);
        assert_eq!(
            frame.backend().buffer()[(cancel.x, cancel.y - 2)].symbol(),
            "─"
        );
        let code_row = hit(&a, Hit::Key(Char('t')));
        let expiry = hit(&a, Hit::ShareExpiry(0));
        assert_eq!(code_row.y - expiry.y, if h < 30 { 1 } else { 2 });
        a.input(Input::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: code_row.right() + 1,
            row: code_row.y,
            modifiers: KeyModifiers::NONE,
        }));
        assert!(!a.share.as_ref().unwrap().no_code);
        for k in [Right, Down, Right, Enter] {
            key(&mut a, k);
        }
        let text = cells(&render(&mut a, w, h));
        assert!(text.contains("✓7天") && text.contains("›提取码[✓]无需提取码Enter切换"));
        for (k, expected) in [
            (Tab, Some(0)),
            (Tab, Some(1)),
            (Tab, None),
            (BackTab, Some(1)),
            (BackTab, Some(0)),
            (BackTab, None),
            (Tab, Some(0)),
            (Right, Some(1)),
            (Up, None),
        ] {
            key(&mut a, k);
            let text = cells(&render(&mut a, w, h));
            assert_eq!(a.share.as_ref().unwrap().focus, expected);
            assert_eq!(text.contains("›提取码"), expected.is_none());
            assert_eq!(text.contains("Enter切换"), expected.is_none());
        }
        key(&mut a, Tab);
        click(&mut a, Hit::Body);
        assert!(a.share.as_ref().unwrap().focus.is_none());
        key(&mut a, Tab);
        key(&mut a, Enter);
        assert!(a.share.is_none() && a.take_requests().is_empty());
    }
}

#[test]
fn share_paths_page_without_omissions_or_changes_to_settings() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut a = setup();
        key(&mut a, F(10));
        key(&mut a, Char('g'));
        let p = a.share.as_mut().unwrap();
        p.sources = (1..=32).map(item).collect();
        p.sources[0].dir = true;
        let first = cells(&render(&mut a, w, h));
        assert!(
            first.contains("将分享1个目录和31个文件") && first.contains("包含目录下的全部子项")
        );
        assert!(first.contains("PgUp/PgDn"));
        let mut pages = first.clone();
        for _ in 0..32 {
            let before = a.share.as_ref().unwrap().scroll;
            key(&mut a, PageDown);
            let p = a.share.as_ref().unwrap();
            if before == p.scroll {
                break;
            }
            pages.push_str(&cells(&render(&mut a, w, h)));
        }
        for i in 1..=32 {
            assert!(
                pages.contains(&format!("/我的文件{i}.txt")),
                "{w}×{h} 缺少第 {i} 项"
            );
        }
        key(&mut a, PageUp);
        assert!(!cells(&render(&mut a, w, h)).contains("/我的文件32.txt"));
        key(&mut a, Home);
        assert_eq!(first, cells(&render(&mut a, w, h)));
        key(&mut a, Tab);
        key(&mut a, Down);
        assert_eq!(a.share.as_ref().unwrap().scroll, 0);
        let path = hit(&a, Hit::Body);
        a.input(Input::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: path.x,
            row: path.y,
            modifiers: KeyModifiers::NONE,
        }));
        let p = a.share.as_ref().unwrap();
        assert_eq!(p.scroll, 1);
        assert_eq!(p.expiry, 0);
        assert!(!p.no_code && cells(&render(&mut a, w, h)).contains("›有效期"));
        assert!(a.take_requests().is_empty());
    }
}

#[test]
fn share_path_continuations_touch_and_distinct_entries_keep_spacing() {
    let mut a = setup();
    a.emoji = false;
    for k in [Char(' '), Down, Char(' '), F(10), Char('g')] {
        key(&mut a, k);
    }
    a.share.as_mut().unwrap().sources[0].path = format!("/{}末尾", "长".repeat(32));
    for h in [29, 30] {
        let text = cells(&render(&mut a, 100, h));
        let mut rows = text.lines();
        let first = rows.position(|line| line.contains("/长")).unwrap();
        assert!(text.lines().nth(first + 1).unwrap().contains("末尾"));
        assert!(
            text.lines()
                .nth(first + if h < 30 { 2 } else { 3 })
                .unwrap()
                .contains("/我的文件2.txt")
        );
        assert!(!text.contains("📝"));
    }
}

fn shared_item(i: usize) -> Item {
    Item {
        id: format!("share:{i}"),
        size: Some(123),
        ..item(i)
    }
}

fn folder(items: Vec<Item>, total: usize) -> Reply {
    Reply::Folder {
        title: "测试分享".into(),
        permanent: Some(true),
        expires_at: None,
        items,
        total: Some(total),
    }
}

fn opened(items: Vec<Item>, total: usize) -> App {
    let mut a = setup();
    key(&mut a, Char('o'));
    a.input(Input::Paste(
        "https://caiyun.139.com/w/i/PasteExample".into(),
    ));
    key(&mut a, Enter);
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: folder(items, total),
    });
    a
}

fn shared_draft(a: &mut App, op: Operation) -> Draft {
    let requests = a.take_requests();
    assert!(!format!("{requests:?}").contains("PasteExample"));
    let [Request::PrepareShare { draft, access }] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    assert!(access.input.ends_with("PasteExample"));
    assert_eq!(draft.op, op);
    draft.clone()
}

fn shared_plan(draft: &Draft) -> Plan {
    Plan {
        id: "testplan".into(),
        offset: 0,
        available: Some(1000),
        metrics: vec![],
        summary: String::new(),
        rows: draft
            .sources
            .iter()
            .map(|v| PlanRow {
                source: v.clone(),
                target: format!("{}/{}", draft.target.trim_end_matches('/'), v.name),
                note: String::new(),
                decision: Decision::Apply,
                choices: vec![Decision::Apply],
            })
            .collect(),
    }
}

#[test]
fn receiver_details_target_only_the_open_file_and_restore_selection() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut a = opened(vec![shared_item(1), shared_item(2)], 2);
        let text = cells(&render(&mut a, w, h));
        for label in [
            "查看分享",
            "测试分享",
            "长期有效",
            "共2项",
            "修改时间",
            "大小",
            "d下载",
            "s转存",
        ] {
            assert!(text.contains(label), "{label} {text}");
        }
        click(&mut a, Hit::Check(0));
        assert!(cells(&render(&mut a, w, h)).contains("已选1项"));
        click(&mut a, Hit::Row(1));
        click(&mut a, Hit::Row(1));
        let text = cells(&render(&mut a, w, h));
        for label in [
            "文件详情",
            "我的文件2.txt",
            "暂不支持在线预览",
            "d下载",
            "s转存",
        ] {
            assert!(text.contains(label), "{label} {text}");
        }
        key(&mut a, Char('d'));
        let draft = shared_draft(&mut a, Operation::Download);
        assert_eq!(draft.sources, [shared_item(2)]);
        key(&mut a, Esc);
        assert!(matches!(
            a.take_requests().as_slice(),
            [Request::CancelPrepare]
        ));
        a.receive(Event::PrepareCancelled);
        assert!(cells(&render(&mut a, w, h)).contains("文件详情"));
        key(&mut a, Esc);
        key(&mut a, Char('d'));
        let draft = shared_draft(&mut a, Operation::Download);
        assert_eq!(draft.sources, [shared_item(1)]);
        a.receive(Event::Preview(shared_plan(&draft)));
        let text = cells(&render(&mut a, w, h));
        assert!(
            text.contains("更换目录") && text.contains("开始下载"),
            "{text}"
        );
        key(&mut a, F(8));
        assert!(matches!(
            a.take_requests().as_slice(),
            [Request::Browse {
                query: View::Local(_),
                ..
            }]
        ));
        key(&mut a, Esc);
        key(&mut a, Char('y'));
        key(&mut a, Char('y'));
        let writes = a.take_requests();
        acknowledge(&mut a, &writes);
        assert!(cells(&render(&mut a, w, h)).contains("已接收"));
    }
}

#[test]
fn receiver_select_all_cancel_duplicate_and_parent_restore() {
    let mut dir = shared_item(0);
    dir.dir = true;
    let mut a = opened(
        std::iter::once(dir)
            .chain((1..100).map(shared_item))
            .collect(),
        101,
    );
    key(&mut a, Char(' '));
    key(&mut a, Char('a'));
    let (id, action) = request(&mut a);
    assert!(matches!(action, Action::Open { page: 2, .. }));
    key(&mut a, Esc);
    a.receive(Event::Share {
        id,
        reply: folder(vec![shared_item(100)], 101),
    });
    assert_eq!(a.share.as_ref().unwrap().folder.nodes.len(), 100);
    key(&mut a, Char('a'));
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: folder(vec![shared_item(1)], 101),
    });
    assert_eq!(a.share.as_ref().unwrap().folder.checked.len(), 1);
    assert!(cells(&render(&mut a, 80, 24)).contains("重名"));
    click(&mut a, Hit::Key(Char('a')));
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: folder(vec![shared_item(100)], 101),
    });
    assert!(cells(&render(&mut a, 80, 24)).contains("已选101项"));
    key(&mut a, Enter);
    let (id, _) = request(&mut a);
    a.receive(Event::Share {
        id,
        reply: folder(vec![], 0),
    });
    assert!(cells(&render(&mut a, 80, 24)).contains("空目录"));
    key(&mut a, Char('d'));
    key(&mut a, Char('s'));
    assert!(a.take_requests().is_empty());
    key(&mut a, Backspace);
    assert_eq!(a.share.as_ref().unwrap().folder.checked.len(), 101);
    key(&mut a, Char('a'));
    assert!(a.share.as_ref().unwrap().folder.checked.is_empty());
}

#[test]
fn receiver_save_keeps_picker_on_failure_and_submits_only_once() {
    let mut a = opened(vec![shared_item(1), shared_item(2)], 2);
    key(&mut a, Char('a'));
    key(&mut a, Char('s'));
    let requests = a.take_requests();
    let [
        Request::Browse {
            view,
            query: View::Directory(_),
            ..
        },
    ] = requests.as_slice()
    else {
        panic!("{requests:?}")
    };
    page(&mut a, *view, 1, vec![], false);
    let text = cells(&render(&mut a, 80, 24));
    for label in ["已选2项", "转存到我的云盘", "F7新建文件夹", "F9转存到此处"] {
        assert!(text.contains(label), "{label} {text}");
    }
    key(&mut a, F(7));
    assert!(cells(&render(&mut a, 80, 24)).contains("取消转存仍保留"));
    key(&mut a, Esc);
    key(&mut a, F(9));
    let draft = shared_draft(&mut a, Operation::SaveShare);
    assert_eq!(draft.sources, [shared_item(1), shared_item(2)]);
    a.receive(Event::Error("目标已存在".into()));
    let text = cells(&render(&mut a, 80, 24));
    assert!(
        text.contains("目标已存在") && text.contains("转存到此处"),
        "{text}"
    );
    key(&mut a, F(9));
    let draft = shared_draft(&mut a, Operation::SaveShare);
    a.receive(Event::Preview(shared_plan(&draft)));
    key(&mut a, F(9));
    let writes = a.take_requests();
    let [
        Request::Write {
            id,
            write: Write::Commit { decisions, .. },
        },
    ] = writes.as_slice()
    else {
        panic!("{writes:?}")
    };
    assert_eq!(decisions, &[Decision::Apply, Decision::Apply]);
    completed(&mut a, id, Operation::SaveShare, 2);
    let text = cells(&render(&mut a, 80, 24));
    assert!(
        text.contains("已转存2项") && text.contains("已选2项"),
        "{text}"
    );
}

fn completed(a: &mut App, id: &str, op: Operation, total: usize) {
    a.receive(Event::Receipt {
        id: id.to_owned(),
        accepted: true,
        message: String::new(),
        background: Some(crate::protocol::Background {
            job: id.to_owned(),
            op,
            total,
            done: total,
            pending: 0,
            running: 0,
            checking: 0,
            unknown: 0,
            skipped: 0,
            label: String::new(),
            offset: None,
            objects: vec![],
            issues: vec![],
        }),
    });
}

#[test]
fn receiver_invalid_download_target_can_be_replaced_without_losing_selection() {
    let mut a = opened(vec![shared_item(1)], 1);
    key(&mut a, Tab);
    render(&mut a, 80, 24);
    click(&mut a, Hit::Key(Enter));
    assert!(cells(&render(&mut a, 80, 24)).contains("文件详情"));
    key(&mut a, Char('d'));
    let before = shared_draft(&mut a, Operation::Download);
    a.receive(Event::Error("空间不足".into()));
    assert!(cells(&render(&mut a, 80, 24)).contains("F8更换目录"));
    key(&mut a, F(8));
    let requests = a.take_requests();
    let [Request::Browse { view, .. }] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    a.receive(Event::Page {
        view: *view,
        path: "/other".into(),
        page: 1,
        items: vec![],
        more: false,
        total: None,
    });
    key(&mut a, F(9));
    let after = shared_draft(&mut a, Operation::Download);
    assert_eq!(before.sources, after.sources);
    assert_eq!(after.target, "/other");
}

#[test]
fn receiver_create_folder_refreshes_picker_without_submitting_save() {
    let mut a = opened(vec![shared_item(1)], 1);
    key(&mut a, Char('s'));
    let requests = a.take_requests();
    let [Request::Browse { view, .. }] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    page(&mut a, *view, 1, vec![], false);
    key(&mut a, F(7));
    a.input(Input::Paste("归档".into()));
    key(&mut a, F(9));
    let requests = a.take_requests();
    let [Request::Prepare(draft)] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    assert_eq!(draft.op, Operation::Mkdir);
    assert_eq!(draft.target, "/归档");
    let mut plan = shared_plan(draft);
    plan.rows.push(PlanRow {
        source: Item {
            dir: true,
            ..Default::default()
        },
        target: draft.target.clone(),
        note: String::new(),
        decision: Decision::Apply,
        choices: vec![Decision::Apply],
    });
    a.receive(Event::Preview(plan));
    let writes = a.take_requests();
    let [Request::Write { id, .. }] = writes.as_slice() else {
        panic!("{writes:?}")
    };
    completed(&mut a, id, Operation::Mkdir, 1);
    let requests = a.take_requests();
    let [
        Request::Browse {
            view,
            query: View::Directory(path),
            ..
        },
    ] = requests.as_slice()
    else {
        panic!("{requests:?}")
    };
    assert_eq!(path, "/");
    page(
        &mut a,
        *view,
        1,
        vec![Item {
            name: "归档".into(),
            path: "/归档".into(),
            dir: true,
            ..Default::default()
        }],
        false,
    );
    let text = cells(&render(&mut a, 80, 24));
    assert!(
        text.contains("归档") && text.contains("转存到此处"),
        "{text}"
    );
    key(&mut a, Esc);
    assert!(a.take_requests().is_empty());
}
