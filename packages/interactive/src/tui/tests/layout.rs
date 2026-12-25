use super::*;
use crate::protocol::{Action, Scope};
use ratatui::layout::Rect;

fn hit(app: &App, target: Hit) -> Rect {
    app.hits.iter().find(|(_, h)| *h == target).unwrap().0
}

#[test]
fn file_grid_matches_panel_gutters_focus_and_footer_at_each_size() {
    let mut app = online(true);
    app.color = true;
    app.emoji = true;
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(1), item(2)], false);
    for (w, h, x, y, stride) in [(80, 24, 1, 4, 1), (100, 30, 24, 5, 2), (120, 36, 24, 5, 2)] {
        let screen = render(&mut app, w, h);
        let b = screen.backend().buffer();
        assert_eq!(b[(x, 1)].symbol(), "╭");
        assert_eq!(b[(w - 2, h - 4)].symbol(), "╯");
        assert_eq!(b[(x + 8, 3)].symbol(), "名");
        assert_eq!(b[(x + 2, y)].symbol(), "›");
        assert_eq!(b[(x + 8, y)].symbol(), "📝");
        assert_eq!(b[(x + 11, y)].symbol(), "我");
        assert_eq!(b[(x + 2, y)].bg, Color::Rgb(48, 48, 48));
        assert_eq!(b[(x + 2, y + stride)].bg, Color::Reset);
        assert_eq!(b[(w - 4, y)].symbol(), "0");
        assert_eq!(b[(2, h - 2)].symbol(), "●");
        assert_eq!(hit(&app, Hit::Check(0)), Rect::new(x + 4, y, 3, 1));
        assert_eq!(hit(&app, Hit::Row(1)).y, y + stride);
        assert_eq!(hit(&app, Hit::Key(KeyCode::Char('u'))).y, 1);
        assert_eq!(hit(&app, Hit::Key(KeyCode::F(10))).y, h - 5);
        assert_eq!(app.hits.iter().any(|(_, h)| *h == Hit::NavArea), w >= 100);
        key(&mut app, KeyCode::Tab);
        let tools = render(&mut app, w, h);
        assert_eq!(tools.backend().buffer()[(x + 2, y)].bg, Color::Reset);
        key(&mut app, KeyCode::Esc);
    }
}

#[test]
fn file_menu_has_exclusive_hits_and_keeps_batch_separate_from_current_item() {
    let mut app = online(true);
    app.color = true;
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(1), item(2)], false);
    app.take_requests();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Enter);
    let screen = render(&mut app, 100, 30);
    let b = screen.backend().buffer();
    assert_eq!(b[(25, 5)].symbol(), "╭");
    assert_eq!(b[(27, 10)].bg, Color::Rgb(59, 59, 59));
    assert_eq!(b[(26, 6)].bg, Color::Rgb(32, 32, 32));
    assert_eq!(b[(3, 1)].fg, Color::Rgb(104, 104, 104));
    assert!(
        !app.hits
            .iter()
            .any(|(_, hit)| matches!(hit, Hit::Row(_) | Hit::Check(_)))
    );
    key(&mut app, KeyCode::Char('i'));
    let info = cells(&render(&mut app, 80, 24));
    assert!(info.contains("文件详情") && info.contains("我的文件2.txt") && info.contains("d下载"));
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::F(10));
    let menu = cells(&render(&mut app, 80, 24));
    assert!(menu.contains("已选2项"));
    assert!(!menu.contains("重命名"));
    assert!(!menu.contains("查看详情"));
    click(&mut app, Hit::Key(KeyCode::Esc));
    assert!(app.dialogs.is_empty());
    assert_eq!(app.files.checked.len(), 2);
    assert!(app.take_requests().is_empty());
}

#[test]
fn transfer_meter_uses_interior_tip_and_row_action_targets_its_task() {
    let mut app = online(true);
    let make = |id: &str, bytes, total, status| Task {
        id: id.into(),
        name: id.into(),
        op: Operation::Download,
        bytes,
        total,
        ..recovery::task(status)
    };
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![
            make("已暂停", 999, Some(1000), Status::Paused),
            make("起点", 0, Some(1000), Status::Running),
            make("刚开始", 1, Some(1000), Status::Running),
            make("未知", 5, None, Status::Running),
        ],
    );
    app.take_requests();
    key(&mut app, KeyCode::Char('2'));
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let screen = render(&mut app, w, h);
        let b = screen.backend().buffer();
        let meter = |index| {
            let row = hit(&app, Hit::Row(index));
            (row.x..row.right())
                .map(|x| b[(x, row.y + 1)].symbol())
                .collect::<String>()
        };
        assert!(!meter(0).contains('>'));
        assert!(meter(1).contains("[>-"));
        assert!(!meter(2).contains('%'));
        assert!(meter(3).contains(">-]"));
    }
    click(&mut app, Hit::Pause(3));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Write{write:Write::Control{scope:Scope::Task(id),action:Action::Resume,..},..}] if id=="已暂停")
    );
}

#[test]
fn narrow_menu_and_long_address_do_not_replace_the_list_or_footer() {
    let mut app = online(true);
    app.peer = "[2001:db8:1234:5678:abcd:abcd:abcd:abcd]:13980".into();
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(1)], false);
    let screen = render(&mut app, 80, 24);
    assert_eq!(screen.backend().buffer()[(2, 23)].symbol(), "●");
    assert!(cells(&screen).contains(&app.peer));
    click(&mut app, Hit::Key(KeyCode::Char('m')));
    let screen = render(&mut app, 80, 24);
    assert_eq!(screen.backend().buffer()[(23, 5)].symbol(), "╭");
    assert_eq!(screen.backend().buffer()[(1, 1)].symbol(), "╭");
    click(&mut app, Hit::Nav(Page::Settings));
    assert!(!app.nav);
    assert_eq!(app.page, Page::Settings);
}

#[test]
fn long_last_name_wraps_above_the_file_actions() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut app = online(true);
        let view = app.files.id;
        let mut files: Vec<_> = (0..60).map(item).collect();
        let name = format!("{}结尾.txt", "目录".repeat(44));
        files.push(Item {
            path: format!("/{name}"),
            name,
            ..item(60)
        });
        page(&mut app, view, 1, files, false);
        key(&mut app, KeyCode::End);
        let screen = render(&mut app, w, h);
        let text = cells(&screen);
        assert!(text.contains("结尾.txt"));
        assert!(text.contains("F10更多"));
        assert!(
            app.hits
                .iter()
                .filter(|(_, target)| *target == Hit::Row(60))
                .all(|(row, _)| row.y < h - 5)
        );
    }
}

#[test]
fn trash_uses_deletion_date_and_separates_zero_days_from_unknown() {
    let mut app = online(true);
    app.color = true;
    key(&mut app, KeyCode::Char('4'));
    let view = app.trash.id;
    page(
        &mut app,
        view,
        1,
        vec![
            Item {
                remaining_days: Some(0),
                ..item(1)
            },
            item(2),
        ],
        false,
    );
    let screen = render(&mut app, 100, 30);
    let text = cells(&screen);
    assert!(text.contains("删除时间(UTC+8)"));
    assert!(text.contains("0天"));
    assert!(text.contains("未知"));
    assert_eq!(
        screen.backend().buffer()[(92, 5)].fg,
        Color::Rgb(226, 185, 124)
    );
    key(&mut app, KeyCode::Enter);
    let details = cells(&render(&mut app, 80, 24));
    assert!(
        details.contains("回收站详情")
            && details.contains("删除时间")
            && details.contains("(UTC+8)")
            && details.contains("剩余时间0天")
    );
    assert!(!details.contains("修改时间"));
}

#[test]
fn detail_and_form_keep_their_grid_and_exclusive_actions_on_resize() {
    let mut app = online(true);
    app.color = true;
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(1)], false);
    key(&mut app, KeyCode::Char('i'));
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let terminal = render(&mut app, w, h);
        let b = terminal.backend().buffer();
        let (x, y) = ((w - 62) / 2, (h - 15) / 2);
        assert_eq!(b[(x, y)].symbol(), "╭");
        assert_eq!(b[(x + 3, y + 5)].symbol(), "文");
        assert_eq!(b[(x + 19, y + 5)].symbol(), "0");
        assert_eq!(b[(x + 3, y + 10)].symbol(), "─");
        assert_eq!(
            hit(&app, Hit::DialogButton(0)),
            Rect::new(x + 3, y + 12, 12, 1)
        );
        assert_eq!(hit(&app, Hit::DialogButton(1)).right(), x + 59);
        assert!(!app.hits.iter().any(|(_, hit)| matches!(hit, Hit::Row(_))));
    }
    click(&mut app, Hit::DialogButton(0));
    key(&mut app, KeyCode::Char('/'));
    app.input(Input::Paste(format!("{}末尾", "中文".repeat(50))));
    let form = render(&mut app, 80, 24);
    assert!(cells(&form).contains("末尾"));
    assert_eq!(form.backend().buffer()[(14, 9)].bg, Color::Rgb(48, 48, 48));
    assert_eq!(hit(&app, Hit::Key(KeyCode::F(9))).y, 14);
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('?'));
    let help = cells(&render(&mut app, 80, 24));
    assert!(help.contains("PgUp") && help.contains("提交标有F9的操作"));
}

#[test]
fn source_picker_preserves_its_tools_and_resolves_relative_paths() {
    for local in [true, false] {
        let mut app = online(local);
        app.take_requests();
        key(&mut app, KeyCode::Char('u'));
        let requests = app.take_requests();
        let [Request::Browse { view, .. }] = requests.as_slice() else {
            panic!("应列出服务主机目录")
        };
        app.receive(Event::Page {
            view: *view,
            path: "/工作区".into(),
            page: 1,
            items: vec![item(1)],
            more: false,
            total: Some(1),
        });
        for (w, h) in [(100, 30), (80, 24)] {
            let text = cells(&render(&mut app, w, h));
            assert!(text.contains(if local {
                "选择本地文件"
            } else {
                "选择服务主机上的来源"
            }));
            let row = hit(&app, Hit::Key(KeyCode::F(9))).y;
            for code in [KeyCode::Char('e'), KeyCode::Char('t'), KeyCode::Esc] {
                assert!(
                    app.hits
                        .iter()
                        .any(|(r, h)| *h == Hit::Key(code) && r.y == row)
                );
            }
            assert_eq!(hit(&app, Hit::Key(KeyCode::Char('a'))).y, row - 3);
        }
        click(&mut app, Hit::Key(KeyCode::Char('e')));
        assert!(matches!(app.dialogs.last(),Some(Dialog::Input{value,..}) if value.is_empty()));
        let manual = cells(&render(&mut app, 80, 24));
        assert!(manual.contains("/工作区") && manual.contains("F9定位"));
        app.input(Input::Paste("资料".into()));
        click(&mut app, Hit::Key(KeyCode::F(9)));
        assert!(
            matches!(app.take_requests().as_slice(),[Request::Browse{query:View::Local(path),..}] if path=="/工作区/资料")
        );
    }
}

#[test]
fn parent_marker_uses_two_ascii_dots_in_the_checkbox_column() {
    let mut app = online(true);
    let view = app.files.id;
    page(
        &mut app,
        view,
        1,
        vec![Item {
            dir: true,
            ..item(1)
        }],
        false,
    );
    key(&mut app, KeyCode::Enter);
    let child = app.files.id;
    page(&mut app, child, 1, vec![item(2)], false);
    for (w, h) in [(80, 24), (120, 36)] {
        for icons in [true, false] {
            app.emoji = icons;
            let terminal = render(&mut app, w, h);
            let b = terminal.backend().buffer();
            let x = hit(&app, Hit::Check(1)).x;
            let y = hit(&app, Hit::Row(0)).y;
            assert!(!app.hits.iter().any(|(_, h)| *h == Hit::Check(0)));
            if icons {
                let marker = (x..x + 4)
                    .map(|col| b[(col, y)].symbol())
                    .collect::<String>();
                assert_eq!(marker, "..  ");
            }
            assert_eq!(b[(if icons { x + 4 } else { x }, y)].symbol(), "上");
        }
    }
}

#[test]
fn completed_detail_switches_by_id_and_only_clears_the_selected_record() {
    let mut app = online(true);
    let mut task = Task {
        op: Operation::Download,
        name: "会议记录.txt".into(),
        target: r"C:\下载\会议记录.txt".into(),
        total: Some(8),
        bytes: 8,
        ..recovery::task(Status::Running)
    };
    snapshot(&mut app, 1, Account::Ready, vec![task.clone()]);
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Right);
    let running = cells(&render(&mut app, 100, 30));
    assert!(running.contains("100%") && running.contains("Del取消任务"));
    task.status = Status::Done;
    task.revision += 1;
    let mut other = task.clone();
    other.id = "other".into();
    other.name = "照片.jpg".into();
    snapshot(&mut app, 1, Account::Ready, vec![other, task.clone()]);
    app.take_requests();
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let terminal = render(&mut app, w, h);
        let (x, y) = ((w - 62) / 2, (h - 19) / 2);
        let b = terminal.backend().buffer();
        assert_eq!(b[(x, y)].symbol(), "╭");
        assert_eq!(b[(x + 3, y + 5)].symbol(), "[");
        assert_eq!(b[(x + 3, y + 7)].symbol(), "目");
        assert_eq!(b[(x + 3, y + 9)].symbol(), "当");
        assert_eq!(b[(x + 3, y + 14)].symbol(), "─");
        assert_eq!(hit(&app, Hit::DialogButton(0)).x, x + 3);
        assert_eq!(hit(&app, Hit::DialogButton(1)).right(), x + 59);
        assert!(!app.hits.iter().any(|(_, h)| *h == Hit::DialogButton(2)));
        let text = cells(&terminal);
        assert!(text.contains(r"目标目录C:\下载") && !text.contains(&task.target));
        assert!(text.contains("100%8B") && !text.contains("8/8B"));
        assert!(text.contains("当前状态已完成") && text.contains("Del移除任务"));
        assert!(!text.contains("来源：") && !text.contains("复制路径"));
    }
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Text { button: 0, .. })
    ));
    click(&mut app, Hit::Key(KeyCode::Char('i')));
    let record = cells(&render(&mut app, 80, 24));
    assert!(record.contains(&task.target) && record.contains("复制路径"));
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('p'));
    key(&mut app, KeyCode::Delete);
    key(&mut app, KeyCode::Delete);
    assert!(app.take_requests().is_empty());
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Text {
            button: 0,
            danger: true,
            ..
        })
    ));
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Enter);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Write{write:Write::Control{scope:Scope::Task(id),action:Action::Clear,revision:8},..}] if id==&task.id)
    );
}

#[test]
fn zero_byte_completed_upload_has_a_full_meter_and_cloud_parent() {
    let mut app = online(true);
    let task = Task {
        op: Operation::Upload,
        total: Some(0),
        name: "空文件.txt".into(),
        target: "/空文件.txt".into(),
        ..recovery::task(Status::Done)
    };
    snapshot(&mut app, 1, Account::Ready, vec![task]);
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Enter);
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("100%0B") && text.contains("目标目录/") && !text.contains("目标目录/空文件")
    );
}
