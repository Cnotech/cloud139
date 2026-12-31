use super::*;
use crate::protocol::{Action, Scope};
use ratatui::layout::Rect;

pub(super) fn hit(app: &App, target: Hit) -> Rect {
    app.hits.iter().find(|(_, h)| *h == target).unwrap().0
}

#[test]
fn username_above_quota_tracks_the_server_account_even_before_usage_arrives() {
    let mut app = online(false);
    app.emoji = true;
    app.receive(Event::Quota {
        used: 10,
        total: 100,
    });
    for height in [24, 30] {
        let text = cells(&render(&mut app, 100, height));
        let mut rows = text.lines().skip(usize::from(height - 6));
        assert!(rows.next().unwrap().starts_with("│🧑test-1│"));
        assert!(rows.next().unwrap().contains("10/100B│"));
    }
    snapshot(&mut app, 2, Account::Ready, vec![]);
    let text = cells(&render(&mut app, 100, 24));
    assert!(!text.contains("test-1"));
    assert!(text.contains("🧑test-2"));
    assert!(text.contains("容量未知"));
    app.username = Some("中文长用户名测试".into());
    assert!(cells(&render(&mut app, 100, 24)).contains("│🧑中文长用户名…│"));
    app.emoji = false;
    assert!(cells(&render(&mut app, 100, 24)).contains("│中文长用户名测试│"));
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
        let text = cells(&screen);
        let footer = text.lines().nth(usize::from(h - 2)).unwrap();
        assert!(footer.contains("Enter操作"));
        assert!(!text.contains("●"));
        assert_eq!(hit(&app, Hit::Check(0)), Rect::new(x + 4, y, 3, 1));
        assert_eq!(hit(&app, Hit::Row(1)).y, y + stride);
        assert_eq!(hit(&app, Hit::Key(KeyCode::Char('u'))).y, h - 2);
        assert_eq!(hit(&app, Hit::Key(KeyCode::F(10))).y, h - 2);
        assert_eq!(app.hits.iter().any(|(_, h)| *h == Hit::NavArea), w >= 100);
        key(&mut app, KeyCode::Tab);
        let tools = render(&mut app, w, h);
        assert_eq!(tools.backend().buffer()[(x + 2, y)].bg, Color::Reset);
        key(&mut app, KeyCode::Esc);
    }
}

#[test]
fn window_height_sets_the_same_gap_for_all_pages_and_navigation() {
    use crate::protocol::{Rule, RuleSpec};
    let mut app = online(true);
    let tasks = [Status::Running, Status::Running, Status::Done, Status::Done]
        .into_iter()
        .enumerate()
        .map(|(i, status)| Task {
            id: i.to_string(),
            ..recovery::task(status)
        })
        .collect();
    snapshot(&mut app, 1, Account::Ready, tasks);
    key(&mut app, KeyCode::Char('4'));
    for id in [app.files.id, app.trash.id] {
        page(&mut app, id, 1, vec![item(1), item(2)], false);
    }
    app.rules = (0..16)
        .map(|i| Rule {
            id: i.to_string(),
            paused: i >= 12,
            revision: 1,
            last_attempt: None,
            last_success: None,
            next_run: 0,
            last_error: None,
            issues: 0,
            breakdown: [0; 5],
            delayed: [0; 3],
            stable_at: None,
            detail: String::new(),
            spec: RuleSpec {
                name: format!("规则{i}"),
                local: "/资料".into(),
                cloud: "/备份".into(),
                upload: true,
                interval_minutes: 15,
                stable_for: 60,
                excludes: vec![],
            },
        })
        .collect();
    for (w, h, gap) in [
        (80, 24, 0),
        (100, 28, 0),
        (120, 29, 0),
        (100, 30, 1),
        (80, 30, 1),
        (120, 36, 1),
        (100, 24, 0),
    ] {
        for page in [
            Page::Files,
            Page::Transfers,
            Page::Sync,
            Page::Trash,
            Page::Settings,
        ] {
            app.page = page;
            key(&mut app, KeyCode::Home);
            render(&mut app, w, h);
            let assert_gap = |a, b| {
                let first = hit(&app, a);
                let next = hit(&app, b);
                assert_eq!(next.y - first.bottom(), gap, "{page:?} {w}×{h}");
            };
            assert_gap(Hit::Row(0), Hit::Row(1));
            if w >= 100 {
                assert_gap(Hit::Nav(Page::Files), Hit::Nav(Page::Transfers));
            }
            if page == Page::Transfers {
                assert_gap(Hit::Row(2), Hit::Row(3));
            }
            if page == Page::Settings {
                assert_gap(Hit::Row(4), Hit::Row(5));
                assert_gap(Hit::Row(5), Hit::Row(6));
                assert!(hit(&app, Hit::Row(6)).bottom() <= h - 4);
            }
            if page == Page::Sync {
                key(&mut app, KeyCode::End);
                render(&mut app, w, h);
                assert!(hit(&app, Hit::Row(15)).bottom() <= h - 4);
            }
        }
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
    assert_eq!(b[(23, 3)].symbol(), "╭");
    assert_eq!(b[(25, 7)].bg, Color::Rgb(59, 59, 59));
    assert_eq!(b[(26, 4)].bg, Color::Rgb(32, 32, 32));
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
fn file_menu_spacing_tracks_resize_within_each_group() {
    let mut app = online(true);
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(1)], false);
    for (code, count) in [(KeyCode::Enter, 7), (KeyCode::F(10), 11)] {
        key(&mut app, code);
        for (height, stride) in [(29, 1), (30, 2), (36, 2), (24, 1)] {
            let text = cells(&render(&mut app, 80, height));
            let row = |i| hit(&app, Hit::DialogButton(i));
            for i in 1..count {
                let distance = if i == 8 {
                    if height == 30 { 3 } else { 4 }
                } else {
                    stride
                };
                assert_eq!(row(i).y - row(i - 1).y, distance);
            }
            assert!(
                text.lines()
                    .nth(row(2).y.into())
                    .unwrap()
                    .contains("创建分享链接…g")
            );
            assert!(!text.contains("已发出") && !text.contains("打开链接"));
            let last = if count == 11 {
                "排序方式…s"
            } else {
                "移入回收站Del"
            };
            assert!(
                text.lines()
                    .nth(row(count - 1).y.into())
                    .unwrap()
                    .contains(last)
            );
            assert_eq!(hit(&app, Hit::Key(KeyCode::Esc)).y, row(count - 1).y + 4);
        }
        click(&mut app, Hit::Key(KeyCode::Esc));
    }
}

#[test]
fn transfer_direction_and_name_stay_in_their_columns_when_focus_moves() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut app = online(true);
        let tasks = [("A.txt", Operation::Upload), ("B.txt", Operation::Download)]
            .into_iter()
            .map(|(name, op)| Task {
                id: name.into(),
                name: name.into(),
                op,
                ..recovery::task(Status::Running)
            })
            .collect();
        snapshot(&mut app, 1, Account::Ready, tasks);
        key(&mut app, KeyCode::Char('2'));
        for focused in [0, 1, 0] {
            key(
                &mut app,
                if focused == 0 {
                    KeyCode::Home
                } else {
                    KeyCode::Down
                },
            );
            let terminal = render(&mut app, w, h);
            let buf = terminal.backend().buffer();
            let x = hit(&app, Hit::Row(0)).x;
            for (index, (direction, name)) in [("⬆\u{fe0e}", "A"), ("⬇\u{fe0e}", "B")]
                .into_iter()
                .enumerate()
            {
                let y = hit(&app, Hit::Row(index)).y;
                assert_eq!(
                    buf[(x + 1, y)].symbol(),
                    if index == focused { "›" } else { " " }
                );
                assert_eq!(buf[(x + 3, y)].symbol(), direction);
                assert_eq!(buf[(x + 6, y)].symbol(), name);
            }
        }
    }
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
    click(&mut app, Hit::Row(3));
    let selected = render(&mut app, 120, 36);
    for i in 0..4 {
        let row = hit(&app, Hit::Row(i));
        let buf = selected.backend().buffer();
        assert_eq!(buf[(row.x + 3, row.y)].symbol(), "⬇\u{fe0e}");
        assert_eq!(
            buf[(row.x + 1, row.y)].symbol(),
            if i == 3 { "›" } else { " " }
        );
    }
    click(&mut app, Hit::Key(KeyCode::Char(' ')));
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
    assert!(!cells(&screen).contains(&app.peer));
    assert!(cells(&screen).contains("←菜单"));
    click(&mut app, Hit::Key(KeyCode::Left));
    let screen = render(&mut app, 80, 24);
    assert_eq!(screen.backend().buffer()[(23, 7)].symbol(), "╭");
    assert_eq!(screen.backend().buffer()[(1, 1)].symbol(), "╭");
    click(&mut app, Hit::Nav(Page::Settings));
    assert!(!app.nav);
    assert_eq!(app.page, Page::Settings);
    assert!(cells(&render(&mut app, 80, 24)).contains(&app.peer));
    key(&mut app, KeyCode::Char('m'));
    assert!(app.nav);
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
                .all(|(row, _)| row.y < h - 4)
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
    assert!(text.contains("回收站·2项") && !text.contains("到期后永久删除"));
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
            && details.contains("剩余0天，到期后永久删除")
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
}

#[test]
fn file_footer_keeps_secondary_shortcuts_in_help_and_menus() {
    use KeyCode::{Char, Esc};
    let mut app = online(true);
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(1)], false);
    app.take_requests();
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        for checked in [false, true] {
            if checked {
                key(&mut app, Char(' '));
            }
            let frame = render(&mut app, w, h);
            let text = cells(&frame);
            let footer = text.lines().nth(usize::from(h - 2)).unwrap();
            let menu = if w < 100 { "←菜单" } else { "" };
            let actions = if checked {
                "Space勾选Esc清除选择d下载1项"
            } else if w < 100 {
                "Enter操作Space勾选/搜索u上传d下载"
            } else {
                "Enter操作Space勾选/搜索u上传d下载F5刷新"
            };
            assert_eq!(footer, format!("{menu}{actions}F10更多?帮助q退出"));
            if checked {
                key(&mut app, Esc);
            }
        }
        key(&mut app, Char('o'));
        let text = cells(&render(&mut app, w, h));
        assert!(text.lines().rev().take(2).all(str::is_empty));
        key(&mut app, Esc);
    }
    assert!(app.take_requests().is_empty());
}

#[test]
fn shortcut_help_keeps_navigation_and_only_current_page_hints() {
    let mut app = online(true);
    app.color = true;
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(1)], false);
    app.take_requests();
    key(&mut app, KeyCode::Char('?'));
    assert_row_spacing(&mut app, &["Tab进入操作栏", "Space勾选"]);
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let screen = render(&mut app, w, h);
        let help = cells(&screen);
        assert!(help.contains("快捷键·我的文件"));
        assert!(help.contains("PgUpPgDn逐项移动/每次移动10项"));
        assert!(help.contains("Tab进入操作栏，←→选择，Enter执行"));
        assert!(help.contains("Space勾选多项后按F10批量操作"));
        assert!(help.contains("e输入路径跳转到云端目录"));
        assert!(help.contains("F8查看后台操作"));
        assert!(!help.contains("加载更多") && !help.contains("F9"));
        assert!(help.contains("Esc关闭"));
        let close = hit(&app, Hit::DialogButton(0));
        assert_eq!(
            screen.backend().buffer()[(close.x, close.y)].bg,
            Color::Rgb(250, 250, 250)
        );
    }
    key(&mut app, KeyCode::Esc);
    assert!(app.dialogs.is_empty());
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Char('?'));
    let help = cells(&render(&mut app, 80, 24));
    assert!(help.contains("快捷键·传输") && !help.contains("清除筛选"));
    assert!(!help.contains("批量操作") && !help.contains("跳转到云端目录"));
    click(&mut app, Hit::DialogButton(0));
    assert!(app.dialogs.is_empty());
    assert!(app.take_requests().is_empty());
    key(&mut app, KeyCode::Char('f'));
    key(&mut app, KeyCode::Char('?'));
    assert!(cells(&render(&mut app, 80, 24)).contains("Esc清除筛选，查看全部任务"));
}

#[test]
fn shortcut_help_tracks_search_pagination_and_focus() {
    let mut app = online(true);
    let view = app.files.id;
    page(&mut app, view, 1, vec![], false);
    key(&mut app, KeyCode::Char('/'));
    app.input(Input::Paste("报告".into()));
    key(&mut app, KeyCode::Enter);
    let search = app.files.id;
    page(&mut app, search, 1, vec![item(1)], true);
    key(&mut app, KeyCode::Down);
    app.take_requests();
    key(&mut app, KeyCode::Char('?'));
    let help = cells(&render(&mut app, 80, 24));
    assert!(help.contains("退格返回上级目录或上一视图"));
    assert!(help.contains("Esc上一步"));
    assert!(help.contains("l打开搜索结果所在目录"));
    assert!(help.contains("End滚动到末尾自动加载"));
    key(&mut app, KeyCode::Enter);
    assert!(app.dialogs.is_empty());
    assert_eq!(app.files.cursor.index, 1);

    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Char('?'));
    let tools = cells(&render(&mut app, 80, 24));
    assert!(tools.contains("Enter执行选中操作"));
    assert!(tools.contains("Tab返回列表") && !tools.contains("批量操作"));
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.tools, Some(0));
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Char('?'));
    let nav = cells(&render(&mut app, 80, 24));
    assert!(nav.contains("Enter进入当前页面") && !nav.contains("批量操作"));
    key(&mut app, KeyCode::Esc);
    assert!(app.nav);
    assert!(app.take_requests().is_empty());
}

#[test]
fn picker_filter_keeps_the_list_in_place_and_only_shows_a_cursor_while_typing() {
    for emoji in [true, false] {
        let mut app = online(true);
        app.emoji = emoji;
        app.color = true;
        app.take_requests();
        key(&mut app, KeyCode::Char('u'));
        let [Request::Browse { view, .. }] = app.take_requests()[..] else {
            panic!("应列出上传来源")
        };
        page(&mut app, view, 1, vec![item(1)], false);
        let idle = render(&mut app, 80, 24);
        assert!(!cells(&idle).contains("已选0项"));
        key(&mut app, KeyCode::F(7));
        assert!(cells(&render(&mut app, 80, 24)).contains("尚未选择上传来源"));
        key(&mut app, KeyCode::Esc);
        render(&mut app, 80, 24);
        let first = hit(&app, Hit::PickerRow(0));
        let y = first.y - 2;
        let icon = if emoji { "🔍" } else { "过滤" };
        assert!(
            cells(&idle)
                .lines()
                .nth(y as usize)
                .unwrap()
                .contains(&format!("{icon}直接输入名称或拼音过滤"))
        );
        assert!(!idle.backend().cursor_visible());
        let start = idle.backend().cursor_position();
        assert_eq!((start.x, start.y), (first.x + if emoji { 3 } else { 5 }, y));
        key(&mut app, KeyCode::Char('文'));
        let active = render(&mut app, 80, 24);
        let text = cells(&active);
        assert!(text.contains("Esc清除过滤Space勾选F7查看已选F8输入路径F9下一步"));
        assert!(
            text.lines()
                .nth(y as usize)
                .unwrap()
                .contains(&format!("{icon}文匹配1项"))
        );
        assert_eq!(first, hit(&app, Hit::PickerRow(0)));
        assert!(active.backend().cursor_visible());
        let pos = active.backend().cursor_position();
        assert_eq!((pos.x, pos.y), (start.x + 2, y));
        for x in [first.x, first.right() - 1] {
            assert_ne!(
                active.backend().buffer()[(x, y)].bg,
                idle.backend().buffer()[(x, y)].bg
            );
        }
        key(&mut app, KeyCode::Tab);
        assert!(!render(&mut app, 80, 24).backend().cursor_visible());
    }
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
                "选择上传来源"
            } else {
                "选择服务主机上的来源"
            }));
            let row = hit(&app, Hit::Key(KeyCode::F(9))).y;
            let footer = text.lines().nth(row as usize).unwrap();
            assert!(footer.contains("Esc取消Space勾选F7查看已选F8输入路径F9下一步"));
            assert_eq!(text.matches("Space勾选").count(), 1);
            assert!(!footer.contains("Enter") && !footer.contains("退格"));
            for code in [
                KeyCode::F(8),
                KeyCode::F(7),
                KeyCode::Char(' '),
                KeyCode::Esc,
            ] {
                assert_eq!(hit(&app, Hit::Key(code)).y, row);
            }
            assert!(
                !text.contains("添加来源")
                    && !text.contains("移除末项")
                    && !text.contains("更改目标")
            );
        }
        key(&mut app, KeyCode::Char('1'));
        key(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::Right);
        key(&mut app, KeyCode::Enter);
        assert!(matches!(app.dialogs.last(), Some(Dialog::Picker(p))
            if p.button.is_none() && p.selected == [item(1)]));
        key(&mut app, KeyCode::Tab);
        render(&mut app, 80, 24);
        click(&mut app, Hit::Key(KeyCode::Char(' ')));
        assert!(matches!(app.dialogs.last(), Some(Dialog::Picker(p)) if p.selected.is_empty()));
        key(&mut app, KeyCode::Esc);
        for _ in 0..3 {
            key(&mut app, KeyCode::Tab);
        }
        key(&mut app, KeyCode::Enter);
        assert!(cells(&render(&mut app, 80, 24)).contains("已选来源"));
        app.take_requests();
        key(&mut app, KeyCode::Esc);
        render(&mut app, 80, 24);
        click(&mut app, Hit::PickerCheck(1));
        assert!(matches!(app.dialogs.last(), Some(Dialog::Picker(p))
            if p.button.is_none() && p.selected == [item(1)]));
        render(&mut app, 80, 24);
        click(&mut app, Hit::Key(KeyCode::F(8)));
        assert!(matches!(app.dialogs.last(),Some(Dialog::Input{value,..}) if value.is_empty()));
        let manual = cells(&render(&mut app, 80, 24));
        assert!(
            manual.contains("/工作区")
                && manual.contains("F8定位目录")
                && manual.contains("F9添加到已选")
        );
        app.input(Input::Paste("资料".into()));
        click(&mut app, Hit::Key(KeyCode::F(8)));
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
fn running_detail_updates_bytes_and_speed_without_resizing_the_meter() {
    let mut app = online(true);
    let mut task = Task {
        op: Operation::Download,
        name: "很长的文件名".repeat(10),
        total: Some(1024 * 1024),
        ..recovery::task(Status::Running)
    };
    snapshot(&mut app, 1, Account::Ready, vec![task.clone()]);
    key(&mut app, KeyCode::Char('2'));
    key(&mut app, KeyCode::Enter);
    let initial = cells(&render(&mut app, 80, 24));
    assert!(initial.contains("已传输0B·0%") && initial.contains("传输速度计算中…"));
    assert!(initial.contains(&format!("[{}]", "-".repeat(54))));

    task.bytes = 512 * 1024;
    snapshot(&mut app, 1, Account::Ready, vec![task]);
    for emoji in [true, false] {
        app.emoji = emoji;
        let terminal = render(&mut app, 80, 24);
        let text = cells(&terminal);
        let mut rows = text.lines().skip(4);
        assert!(rows.next().unwrap().contains("…1MB"));
        assert!(rows.next().unwrap().contains("下载到本地已传输512KB·50%"));
        let meter = format!("[{}>{}]", "=".repeat(26), "-".repeat(27));
        assert!(rows.nth(1).unwrap().contains(&meter));
        assert!(text.contains("/s·剩余") && text.contains("p暂停"));
        let b = terminal.backend().buffer();
        assert_eq!(b[(67, 4)].symbol(), "B");
        assert_eq!(b[(67, 5)].symbol(), "%");
        assert_eq!(b[(67, 7)].symbol(), "]");
    }
}

#[test]
fn task_detail_distinguishes_waiting_paused_failed_and_unknown_size() {
    for status in [
        Status::Waiting,
        Status::Paused,
        Status::Failed,
        Status::Running,
    ] {
        let mut app = online(true);
        let task = Task {
            op: Operation::Upload,
            total: (status != Status::Running).then_some(8),
            bytes: if status == Status::Waiting { 0 } else { 4 },
            detail: "上传失败".into(),
            ..recovery::task(status)
        };
        snapshot(&mut app, 1, Account::Ready, vec![task]);
        key(&mut app, KeyCode::Char('2'));
        key(&mut app, KeyCode::Enter);
        let text = cells(&render(&mut app, 80, 24));
        let subtitle = text.lines().nth(5).unwrap();
        let meter = text.lines().nth(7).unwrap();
        assert_eq!(text.contains("传输速度"), status == Status::Running);
        match status {
            Status::Waiting => {
                assert!(subtitle.contains("上传到个人云0%"));
                assert!(meter.contains(&format!("[{}]", "-".repeat(54))));
            }
            Status::Paused | Status::Failed => {
                assert!(subtitle.contains("上传到个人云已传输4B·50%"));
                assert!(meter.contains("=>-"));
                assert_eq!(text.contains("说明上传失败"), status == Status::Failed);
            }
            Status::Running => {
                assert!(subtitle.contains("上传到个人云已传输4B"));
                assert!(!subtitle.contains('%') && !meter.contains('['));
                assert!(!text.contains("剩余"));
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn completed_detail_switches_by_id_and_only_clears_the_selected_record() {
    let mut app = online(true);
    app.color = true;
    let mut task = Task {
        op: Operation::Download,
        name: "会议记录.txt".into(),
        target: r"\\?\C:\下载\会议记录.txt".into(),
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
        assert_eq!(b[(x + 58, y + 2)].symbol(), "B");
        assert_eq!(b[(x + 58, y + 3)].symbol(), "%");
        assert_eq!(b[(x + 3, y + 5)].symbol(), "[");
        assert_eq!(b[(x + 58, y + 5)].symbol(), "]");
        assert_eq!(b[(x + 3, y + 7)].symbol(), "目");
        assert_eq!(b[(x + 3, y + 9)].symbol(), "当");
        assert_eq!(b[(x + 3, y + 14)].symbol(), "─");
        assert_eq!(hit(&app, Hit::DialogButton(0)).x, x + 3);
        assert_eq!(hit(&app, Hit::DialogButton(1)).right(), x + 59);
        assert!(!app.hits.iter().any(|(_, h)| *h == Hit::DialogButton(2)));
        let text = cells(&terminal);
        assert!(text.contains(r"目标目录C:\下载"));
        assert!(!text.contains(r"\\?\") && !text.contains(r"C:\下载\会议记录.txt"));
        assert!(text.contains("会议记录.txt8B") && text.contains("下载到本地100%"));
        assert!(text.contains(&format!("[{}]", "=".repeat(54))));
        assert!(!text.contains("已传输") && !text.contains("传输速度"));
        assert!(text.contains("当前状态已完成") && text.contains("Del移除记录"));
        assert!(!text.contains("c复制路径") && !text.contains("i记录"));
    }
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Text { button: 0, .. })
    ));
    key(&mut app, KeyCode::Char('c'));
    assert!(app.clipboard.is_none());
    assert_eq!(app.dialogs.len(), 1);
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
    let screen = render(&mut app, 80, 24);
    let confirm = hit(&app, Hit::DialogButton(1));
    let cell = &screen.backend().buffer()[(confirm.x, confirm.y)];
    assert_eq!(cell.bg, Color::Rgb(250, 250, 250));
    assert_eq!(cell.fg, Color::Rgb(23, 23, 23));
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
    assert!(text.contains("空文件.txt0B") && text.contains("上传到个人云100%"));
    assert!(text.contains(&format!("[{}]", "=".repeat(54))));
    assert!(text.contains("目标目录/") && !text.contains("目标目录/空文件"));
}

#[test]
fn download_picker_tabs_between_rows_and_visible_buttons() {
    use KeyCode::{BackTab, Char, Down, Enter, Esc, F, Left, Right, Tab, Up};
    for (w, h) in [(80, 24), (120, 36)] {
        let mut app = online(true);
        app.color = true;
        let root = app.files.id;
        page(&mut app, root, 1, vec![item(1)], false);
        app.take_requests();
        key(&mut app, Char('d'));
        let requests = app.take_requests();
        let [Request::Browse { view, .. }] = requests.as_slice() else {
            panic!("应打开下载目录")
        };
        app.receive(Event::Page {
            view: *view,
            path: "/保存位置".into(),
            page: 1,
            more: false,
            total: None,
            items: (1..=2)
                .map(|i| Item {
                    dir: true,
                    ..item(i)
                })
                .collect(),
        });
        key(&mut app, Down);
        let list = render(&mut app, w, h);
        let row = hit(&app, Hit::PickerRow(2));
        assert_eq!(
            row.y - hit(&app, Hit::PickerRow(1)).bottom(),
            u16::from(h >= 30)
        );
        assert_eq!(list.backend().buffer()[(row.x, row.y)].symbol(), "›");
        for (code, action) in [
            (Tab, Esc),
            (Tab, F(8)),
            (Right, F(9)),
            (Left, F(8)),
            (BackTab, Esc),
            (Right, F(8)),
        ] {
            key(&mut app, code);
            let screen = render(&mut app, w, h);
            // 检查列表下方的取消按钮。
            let button = app
                .hits
                .iter()
                .find(|(r, h)| r.y > row.y && *h == Hit::Key(action))
                .unwrap()
                .0;
            let buffer = screen.backend().buffer();
            if action == Esc {
                assert_eq!(button.x, (w - 74) / 2 + 3);
            }
            assert_eq!(buffer[(button.x, button.y)].bg, Color::Rgb(250, 250, 250));
            assert_ne!(buffer[(row.x, row.y)].symbol(), "›");
        }
        key(&mut app, Enter);
        assert!(cells(&render(&mut app, w, h)).contains("F9定位"));
        key(&mut app, Esc);
        key(&mut app, Up);
        let list = render(&mut app, w, h);
        assert_eq!(list.backend().buffer()[(row.x, row.y)].symbol(), "›");
        key(&mut app, BackTab);
        key(&mut app, Tab);
        assert!(
            matches!(app.dialogs.last(),Some(Dialog::Picker(p)) if p.button.is_none() && p.listing.cursor.index==2)
        );
        app.input(Input::Key(KeyEvent::new(Tab, KeyModifiers::SHIFT)));
        assert!(app.take_requests().is_empty());
        key(&mut app, Enter);
        assert!(
            matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if d.op == Operation::Download && d.target == "/保存位置")
        );
    }
}

#[test]
fn mkdir_tabs_highlight_only_the_focused_control_and_keep_the_caret() {
    use KeyCode::{BackTab, Char, Enter, Esc, F, Left, Right, Tab, Up};
    for (w, h) in [(80, 24), (120, 36)] {
        let mut app = online(true);
        app.color = true;
        let view = app.files.id;
        page(&mut app, view, 1, vec![], false);
        app.take_requests();
        key(&mut app, Char('n'));
        app.input(Input::Paste("你是个".into()));
        key(&mut app, Left);
        let form = render(&mut app, w, h);
        let input = hit(&app, Hit::Input);
        let message_is_blank = |screen: &Terminal<TestBackend>| {
            (input.x..input.right())
                .all(|x| screen.backend().buffer()[(x, input.y + 2)].symbol() == " ")
        };
        assert!(message_is_blank(&form));
        assert_eq!(
            form.backend().buffer()[(input.x, input.y)].bg,
            Color::Rgb(48, 48, 48)
        );
        for (code, action) in [
            (Tab, Esc),
            (Tab, F(9)),
            (Right, Esc),
            (Left, F(9)),
            (BackTab, Esc),
        ] {
            key(&mut app, code);
            let screen = render(&mut app, w, h);
            assert!(message_is_blank(&screen));
            let button = app
                .hits
                .iter()
                .find(|(r, h)| r.y > input.y && *h == Hit::Key(action))
                .unwrap()
                .0;
            let buffer = screen.backend().buffer();
            assert_eq!(buffer[(button.x, button.y)].bg, Color::Rgb(250, 250, 250));
            assert_ne!(buffer[(input.x, input.y)].bg, Color::Rgb(48, 48, 48));
        }
        click(&mut app, Hit::Input);
        assert!(matches!(
            app.dialogs.last(),
            Some(Dialog::Input { button: None, .. })
        ));
        app.input(Input::Key(KeyEvent::new(Tab, KeyModifiers::SHIFT)));
        assert!(matches!(
            app.dialogs.last(),
            Some(Dialog::Input {
                button: Some(1),
                ..
            })
        ));
        key(&mut app, Up);
        key(&mut app, Char('一'));
        key(&mut app, BackTab);
        key(&mut app, Tab);
        assert!(
            matches!(app.dialogs.last(), Some(Dialog::Input {button: None, value, ..}) if value == "你是一个")
        );
        assert!(app.take_requests().is_empty());
        key(&mut app, BackTab);
        key(&mut app, Enter);
        assert!(
            matches!(app.take_requests().as_slice(), [Request::Prepare(d)] if d.target == "/你是一个")
        );
        app.receive(Event::Error("创建前检查失败，没有访问权限".into()));
        assert!(
            matches!(app.dialogs.last(), Some(Dialog::Input {button: None, value, at, ..}) if value == "你是一个" && *at == "你是一".len())
        );
        key(&mut app, Tab);
        key(&mut app, Enter);
        assert!(app.dialogs.is_empty() && app.take_requests().is_empty());
    }
}

#[test]
fn windows_paths_are_shortened_for_display_only() {
    use KeyCode::{Char, Down, Enter, Esc, F};
    for action in [Esc, F(9)] {
        let mut app = online(false);
        let raw = r"\\?\D:\我的资料";
        app.receive(Event::Connected {
            peer: "127.0.0.1:37654".into(),
            server_version: env!("CARGO_PKG_VERSION").parse().unwrap(),
            config_path: r"\\?\C:\配置\账号.toml".into(),
            home_dir: Some(raw.into()),
            local: false,
        });
        app.take_requests();
        key(&mut app, Char('6'));
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.contains(r"下载目录D:\我的资料›"));
        assert!(text.contains(r"配置文件C:\配置\账号.toml"));
        key(&mut app, Down);
        key(&mut app, Enter);
        let requests = app.take_requests();
        let [
            Request::Browse {
                view,
                query: View::Local(path),
                ..
            },
        ] = requests.as_slice()
        else {
            panic!("应直接浏览服务主机目录");
        };
        assert_eq!(path, raw);
        app.receive(Event::Page {
            view: *view,
            path: raw.into(),
            page: 1,
            items: vec![],
            more: false,
            total: Some(0),
        });
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.contains(r"D:\我的资料") && !text.contains(r"\\?\"));
        key(&mut app, action);
        assert!(app.dialogs.is_empty());
        assert_eq!(app.download_dir(), raw);
    }
}

#[test]
fn settings_version_opens_a_read_only_dialog_and_preserves_focus() {
    use crate::tui::{app::Content, version::Update};
    use KeyCode::{Char, End, Enter, Esc, Up};
    let current = format!("当前版本v{}", env!("CARGO_PKG_VERSION"));
    for (w, h) in [(80, 24), (100, 30)] {
        let mut app = online(false);
        app.take_requests();
        key(&mut app, Char('6'));
        key(&mut app, End);
        key(&mut app, Up);
        key(&mut app, Up);
        let text = cells(&render(&mut app, w, h));
        let row = hit(&app, Hit::Row(4));
        assert!(text.lines().nth(row.y.into()).unwrap().contains(&current));
        assert!(text.contains("Enter版本详情") && !text.contains("最新版本"));
        key(&mut app, Enter);
        let text = cells(&render(&mut app, w, h));
        assert!(text.contains("版本更新") && text.contains("正在检查更新…"));
        assert!(text.contains("Esc关闭"));
        for label in ["客户端版本", "服务端版本"] {
            assert!(text.contains(&format!("{label}v{}", env!("CARGO_PKG_VERSION"))));
        }
        key(&mut app, Esc);
        assert!(app.dialogs.is_empty());
        render(&mut app, w, h);
        click(&mut app, Hit::Row(4));
        let Some(Dialog::Text {
            content: Content::Version,
            button: 0,
            ..
        }) = app.dialogs.last_mut()
        else {
            panic!("应重新打开版本更新弹窗并聚焦关闭按钮");
        };
        assert!(matches!(app.update, Update::Checking));
        app.update = Update::finished(Some(semver::Version::new(999, 1, 2)));
        let text = cells(&render(&mut app, w, h));
        assert!(text.contains("最新版本v999.1.2") && !text.contains("正在检查更新"));
        assert!(text.contains("↑有新版本可用") && text.contains("建议升级客户端和服务端"));
        click(&mut app, Hit::DialogButton(0));
        assert!(app.dialogs.is_empty() && app.take_requests().is_empty());
        assert_eq!(app.settings.index, 4);
        let settings = cells(&render(&mut app, w, h));
        assert!(settings.contains(&format!("{current}有新版本v999.1.2›")));
        assert!(!settings.contains("最新版本") && app.notice.is_none());
    }
}

#[test]
fn terminal_title_tracks_handshake_disconnect_and_reconnect() {
    let current = env!("CARGO_PKG_VERSION");
    let client = format!("cloud139 v{current}");
    for local in [true, false] {
        let mut app = App::new(local);
        assert_eq!(app.terminal_title(), client);
        for version in ["0.0.1", "999.0.0"] {
            app.receive(connected(local, version));
            assert_eq!(
                app.terminal_title(),
                format!("cloud139 ⚠ 客户端 v{current} / 服务端 v{version}")
            );
            app.receive(Event::Disconnected("已断开".into()));
            assert_eq!(app.terminal_title(), client);
        }
        app.receive(connected(local, current));
        assert_eq!(app.terminal_title(), client);
    }
}

#[test]
fn version_warning_waits_for_ready_expires_and_does_not_repeat_on_reconnect() {
    use std::time::{Duration, Instant};
    for (version, warning, advice) in [
        (
            "0.0.1",
            "服务端版本较旧",
            "建议在传输任务完成后升级并重启服务端",
        ),
        ("999.0.0", "客户端版本较旧", "建议升级并重启客户端"),
    ] {
        let mut app = App::new(false);
        app.receive(connected(false, version));
        snapshot(
            &mut app,
            0,
            Account::Invalid(crate::protocol::VERIFYING_ACCOUNT.into()),
            vec![],
        );
        assert!(app.notice.is_none());
        snapshot(&mut app, 1, Account::Ready, vec![]);
        let now = Instant::now();
        assert!(app.dialogs.is_empty());
        assert!(!app.expire_notice(now + Duration::from_secs(4)));
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.lines().last().unwrap().contains(warning));
        assert!(app.expire_notice(now + Duration::from_secs(5)));
        key(&mut app, KeyCode::Char('6'));
        assert!(cells(&render(&mut app, 80, 24)).contains("⚠版本不一致"));
        click(&mut app, Hit::Row(4));
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.contains(&format!("服务端版本v{version}")));
        assert!(text.contains(warning) && text.contains(advice) && text.contains("Esc关闭"));
        key(&mut app, KeyCode::Esc);
        app.receive(Event::Disconnected("已断开".into()));
        app.receive(connected(false, version));
        snapshot(&mut app, 1, Account::Ready, vec![]);
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.contains("已重新连接") && !text.contains(warning));
        snapshot(&mut app, 2, Account::Ready, vec![]);
        assert!(app.notice.is_none());
        app.receive(Event::Disconnected("已断开".into()));
        app.receive(connected(false, env!("CARGO_PKG_VERSION")));
        snapshot(&mut app, 2, Account::Ready, vec![]);
        assert!(!cells(&render(&mut app, 80, 24)).contains("版本不一致"));
    }
}

#[test]
fn version_dialog_compares_release_precedence_and_ignores_failures() {
    use crate::tui::version::{CURRENT, Update};
    let mut app = online(true);
    key(&mut app, KeyCode::Char('6'));
    render(&mut app, 80, 24);
    click(&mut app, Hit::Row(4));
    for (tag, confirmed, available) in [
        (Some(CURRENT.to_owned()), true, false),
        (Some(format!("{CURRENT}+build.1")), true, false),
        (Some("v0.0.1".into()), false, false),
        (Some("v999.0.0".into()), false, true),
        (None, false, false),
    ] {
        app.update = Update::finished(tag.as_ref().map(|v| v[1..].parse().unwrap()));
        let text = cells(&render(&mut app, 80, 24));
        assert_eq!(text.contains("当前已是最新版本"), confirmed);
        assert_eq!(text.contains("↑有新版本可用"), available);
        assert_eq!(app.terminal_title().contains("有新版本"), available);
        assert_eq!(text.contains("最新版本"), tag.is_some());
        assert!(!text.contains("正在检查更新") && text.contains("Esc关闭"));
        assert!(app.notice.is_none());
    }
}

#[test]
fn version_update_survives_disconnect_and_preserves_mismatch_advice() {
    use crate::tui::version::{CURRENT, Update};
    let mut app = online(false);
    app.update = Update::finished(Some(semver::Version::new(999, 0, 0)));
    app.receive(connected(false, "0.0.1"));
    assert_eq!(
        app.terminal_title(),
        format!("cloud139 ⚠ 客户端 {CURRENT} / 服务端 v0.0.1 · 有新版本 v999.0.0")
    );
    key(&mut app, KeyCode::Char('6'));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains(&format!("当前版本{CURRENT}⚠版本不一致有新版本v999.0.0›")));
    click(&mut app, Hit::Row(4));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("↑有新版本可用") && text.contains("⚠服务端版本较旧"));
    assert!(text.contains("建议在传输任务完成后升级并重启服务端"));
    app.receive(Event::Disconnected("已断开".into()));
    let title = format!("cloud139 {CURRENT} · 有新版本 v999.0.0");
    assert_eq!(app.terminal_title(), title);
    app.receive(connected(false, env!("CARGO_PKG_VERSION")));
    assert_eq!(app.terminal_title(), title);
}

#[test]
fn settings_opens_the_picker_at_the_displayed_download_directory() {
    use KeyCode::{Char, Down, Enter};
    let mut local = online(true);
    key(&mut local, Char('6'));
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(local.download_dir(), cwd.to_str().unwrap());
    let screen = cells(&render(&mut local, 180, 30));
    let cwd = cwd.to_string_lossy().replace(' ', "");
    assert!(screen.contains(&format!("下载目录{cwd}›")));

    let mut remote = online(false);
    remote.receive(Event::Connected {
        peer: "127.0.0.1:37654".into(),
        server_version: env!("CARGO_PKG_VERSION").parse().unwrap(),
        config_path: "/服务主机/账号.toml".into(),
        home_dir: Some("/home/用户".into()),
        local: false,
    });
    key(&mut remote, Char('6'));
    assert!(cells(&render(&mut remote, 80, 24)).contains("下载目录/home/用户›"));
    click(&mut remote, Hit::Row(1));
    key(&mut local, Down);
    key(&mut local, Enter);
    for app in [&mut local, &mut remote] {
        assert!(
            matches!(app.dialogs.as_slice(), [Dialog::Picker(p)] if p.listing.path == app.download_dir() && p.button.is_none())
        );
        let text = cells(&render(app, 80, 24));
        assert!(text.contains("Esc取消") && text.contains("F8输入路径") && text.contains("F9保存"));
    }
}

#[test]
fn settings_config_path_is_read_only_and_exit_keeps_its_action() {
    use super::super::app::Quit;
    use KeyCode::{Char, Down, End, Enter, Up};
    for (w, h) in [
        (80, 24),
        (100, 24),
        (100, 29),
        (100, 30),
        (100, 31),
        (120, 36),
    ] {
        let mut app = online(true);
        app.take_requests();
        key(&mut app, Char('6'));
        let path = format!("/服务主机/{}/账号.toml", "工作目录".repeat(9));
        app.config_path = Some(path.clone());
        let screen = render(&mut app, w, h);
        let text = cells(&screen);
        let row = text
            .lines()
            .position(|line| line.contains("配置文件"))
            .unwrap() as u16;
        assert!(text.contains("账号.toml") && !text.contains("离开界面"));
        let version = hit(&app, Hit::Row(4));
        let relogin = hit(&app, Hit::Row(5));
        let exit = hit(&app, Hit::Row(6));
        assert!(version.y < relogin.y && relogin.y < exit.y);
        assert!(row > hit(&app, Hit::Row(3)).y && version.y > row && exit.y > version.y);
        assert!(exit.y < h - 4);
        assert!(text.lines().nth(exit.y as usize).unwrap().contains("退出"));
        assert!(text.contains("Enter修改"));
        assert!(
            !app.hits
                .iter()
                .any(|(r, h)| matches!(h, Hit::Row(_)) && r.y == row)
        );
        key(&mut app, End);
        key(&mut app, Up);
        assert_eq!(app.settings.index, 5);
        key(&mut app, Down);
        assert_eq!(app.settings.index, 6);
        assert!(app.take_requests().is_empty());
        key(&mut app, Enter);
        assert_eq!(app.quit, Some(Quit::Server));
    }

    let mut remote = online(false);
    key(&mut remote, Char('6'));
    let screen = render(&mut remote, 80, 24);
    assert!(cells(&screen).contains("/服务主机/账号.toml"));
    click(&mut remote, Hit::Row(6));
    assert!(cells(&render(&mut remote, 80, 24)).contains("仅退出客户端"));
    key(&mut remote, Enter);
    assert_eq!(remote.quit, Some(Quit::Client));
}

#[test]
fn message_bar_expires_by_priority_and_survives_disconnection() {
    use super::super::app::NoticeKind;
    use std::time::{Duration, Instant};
    let mut app = online(true);
    let root = app.files.id;
    page(&mut app, root, 1, vec![item(1)], false);
    let now = Instant::now();
    app.notify(NoticeKind::Warning, "路径提醒");
    app.notify(NoticeKind::Success, "成功");
    assert!(!app.expire_notice(now + Duration::from_secs(4)));
    let screen = cells(&render(&mut app, 80, 24));
    assert!(screen.lines().last().unwrap().contains("路径提醒"));
    assert!(app.expire_notice(now + Duration::from_secs(6)));
    app.receive(Event::Disconnected("连接已断开".into()));
    app.notify(NoticeKind::Error, "失败");
    let screen = cells(&render(&mut app, 80, 24));
    assert!(
        screen.contains("我的文件1.txt") && screen.lines().last().unwrap().contains("连接已断开")
    );
    assert!(!app.hits.iter().any(|(_, h)| matches!(h, Hit::Row(_))));
    snapshot(&mut app, 1, Account::Ready, vec![]);
    assert!(cells(&render(&mut app, 80, 24)).contains("已重新连接"));
    assert!(app.expire_notice(Instant::now() + Duration::from_secs(4)));
}
