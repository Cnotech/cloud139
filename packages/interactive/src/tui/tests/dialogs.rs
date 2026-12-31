use super::*;
use crate::protocol::{Action, Rule, RuleSpec, Scope};
use crate::tui::app::{Field, PickPurpose};
use crossterm::event::KeyCode::{Char, Delete, Down, Enter, Esc, F};

fn check_bounds(app: &mut App, width: u16, height: u16) {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let terminal = render(app, w, h);
        let b = terminal.backend().buffer();
        let (x, y) = ((w - width) / 2, (h - height) / 2);
        assert_eq!(b[(x, y)].symbol(), "╭");
        assert_eq!(b[(x + width - 1, y + height - 1)].symbol(), "╯");
    }
}

#[test]
fn file_shortcuts_use_the_highlighted_entry_without_checking_it() {
    for (w, h, dir) in [
        (80, 24, false),
        (80, 24, true),
        (100, 30, false),
        (100, 30, true),
    ] {
        let mut app = online(true);
        let view = app.files.id;
        let target = Item { dir, ..item(2) };
        page(&mut app, view, 1, vec![item(1), target.clone()], false);
        app.take_requests();
        render(&mut app, w, h);
        key(&mut app, Down);
        key(&mut app, F(2));
        assert!(matches!(
            app.dialogs.as_slice(),
            [Dialog::Input { field: Field::Name(draft), value, .. }]
                if draft.op == Operation::Rename && draft.sources == std::slice::from_ref(&target)
                    && value == &target.name
        ));
        key(&mut app, Esc);
        assert!(app.take_requests().is_empty());
        for code in [Char('m'), Char('M'), Char('v')] {
            key(&mut app, code);
            assert!(matches!(
                app.dialogs.as_slice(),
                [Dialog::Picker(p)] if matches!(&p.purpose, PickPurpose::Draft(draft)
                    if draft.op == Operation::Move && draft.sources == std::slice::from_ref(&target))
            ));
            key(&mut app, Esc);
            assert!(matches!(
                app.take_requests().as_slice(),
                [Request::Browse { .. }]
            ));
            assert!(app.files.checked.is_empty());
            assert_eq!(app.files.cursor.index, 1);
        }
    }
}

#[test]
fn file_shortcuts_respect_checked_items_and_reject_batch_rename() {
    let mut app = online(true);
    let view = app.files.id;
    page(&mut app, view, 1, vec![item(1), item(2), item(3)], false);
    for code in [Char(' '), Down, F(2)] {
        key(&mut app, code);
    }
    assert!(matches!(
        app.dialogs.as_slice(),
        [Dialog::Input { field: Field::Name(draft), .. }] if draft.sources == [item(1)]
    ));
    for code in [Esc, Char(' '), Down, F(2)] {
        key(&mut app, code);
    }
    assert!(app.dialogs.is_empty());
    assert!(
        app.notice
            .as_ref()
            .unwrap()
            .text
            .contains("重命名只支持一个条目")
    );
    key(&mut app, Char('m'));
    assert!(matches!(
        app.dialogs.as_slice(),
        [Dialog::Picker(p)] if matches!(&p.purpose, PickPurpose::Draft(draft)
            if draft.op == Operation::Move && draft.sources == [item(1), item(2)])
    ));
}

#[test]
fn more_menu_separates_item_and_directory_actions() {
    let mut app = online(true);
    let id = app.files.id;
    page(
        &mut app,
        id,
        1,
        vec![
            Item {
                dir: true,
                ..item(1)
            },
            item(2),
        ],
        false,
    );
    app.take_requests();
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        key(&mut app, F(10));
        let text = cells(&render(&mut app, w, h));
        let mut tail = text.as_str();
        for label in [
            "选中目录",
            "查看详情",
            "下载",
            "创建分享链接…g",
            "复制路径p",
            "重命名",
            "移入回收站",
            "当前目录",
            "新建文件夹",
            "上传",
            "Esc关闭",
        ] {
            tail = tail.split_once(label).expect(label).1;
        }
        assert!(!text.contains("手动输入路径"));
        key(&mut app, Enter);
        assert!(cells(&render(&mut app, w, h)).contains("文件详情"));
        key(&mut app, Esc);
    }
    key(&mut app, F(10));
    key(&mut app, Char('n'));
    check_bounds(&mut app, 62, 14);
    app.input(Input::Paste("报告".into()));
    assert!(cells(&render(&mut app, 80, 24)).contains("完整路径/报告"));
    key(&mut app, Esc);
    for code in [Char(' '), Down, Char(' '), F(10)] {
        key(&mut app, code);
    }
    render(&mut app, 80, 24);
    click(&mut app, Hit::DialogButton(7));
    assert!(
        matches!(app.dialogs.last(), Some(Dialog::Picker(p)) if p.cloud_target.as_deref()==Some("/") && p.selected.is_empty())
    );
}

#[test]
fn more_menu_copies_checked_paths_in_list_order_and_keeps_copy_to_separate() {
    let mut app = online(true);
    let id = app.files.id;
    let dir = Item {
        dir: true,
        path: "/工作区/资料 夹".into(),
        ..item(1)
    };
    let file = Item {
        path: "/工作区/表格 2.txt".into(),
        ..item(2)
    };
    page(
        &mut app,
        id,
        1,
        vec![dir.clone(), file.clone(), item(3)],
        false,
    );
    app.take_requests();
    for code in [Down, Char(' '), KeyCode::Up, Char(' '), Down, Down, F(10)] {
        key(&mut app, code);
    }
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("已选2项") && text.contains("复制路径p") && text.contains("复制到…c"));
    key(&mut app, Char('p'));
    assert_eq!(
        app.clipboard.take().as_deref(),
        Some("/工作区/资料 夹\n/工作区/表格 2.txt")
    );
    app.copy_notice(
        super::super::app::NoticeKind::Success,
        "已向终端请求复制路径",
    );
    assert!(app.dialogs.is_empty());
    assert_eq!(app.files.checked.len(), 2);
    assert_eq!(app.files.cursor.index, 2);
    assert!(app.take_requests().is_empty());
    key(&mut app, F(10));
    key(&mut app, Char('c'));
    assert!(matches!(app.dialogs.as_slice(), [Dialog::Picker(p)]
        if matches!(&p.purpose, PickPurpose::Draft(draft)
            if draft.op == Operation::Copy && draft.sources == [dir, file])));
}

#[test]
fn more_menu_without_selected_items_does_not_copy_the_current_directory() {
    let mut app = online(true);
    let id = app.files.id;
    page(&mut app, id, 1, vec![], false);
    app.take_requests();
    key(&mut app, F(10));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("当前目录") && !text.contains("复制路径"));
    key(&mut app, Char('p'));
    key(&mut app, Esc);
    assert!(app.clipboard.is_none() && app.take_requests().is_empty());
}

#[test]
fn transfer_actions_keep_pause_and_cancel_separate() {
    for (status, label, action) in [
        (Status::Running, "p暂停", Action::Pause),
        (Status::Paused, "p继续", Action::Resume),
    ] {
        let mut app = online(true);
        snapshot(
            &mut app,
            1,
            Account::Ready,
            vec![Task {
                op: Operation::Download,
                target: "/tmp/test.txt".into(),
                ..recovery::task(status)
            }],
        );
        key(&mut app, Char('2'));
        app.take_requests();
        key(&mut app, Enter);
        check_bounds(&mut app, 62, 19);
        let text = cells(&render(&mut app, 80, 24));
        assert!(
            text.contains("目标目录/tmp") && text.contains(label) && text.contains("Del取消任务")
        );
        assert!(!text.contains("移除记录") && !text.contains("批次"));
        assert!(!text.contains("i记录") && !text.contains("回执步骤"));
        key(&mut app, Char('i'));
        assert_eq!(app.dialogs.len(), 1);
        for code in [Delete, Delete, Enter, Enter, Char('p')] {
            key(&mut app, code);
        }
        assert!(
            matches!(app.take_requests().as_slice(),[Request::Write{write:Write::Control{scope:Scope::Task(id),action:a,..},..}] if id=="task" && *a==action)
        );
    }
}

#[test]
fn task_details_keep_the_rule_visible_and_group_only_multiple_secondary_actions() {
    for (status, label) in [
        (Status::Waiting, "F10更多"),
        (Status::Running, "p暂停"),
        (Status::Paused, "p继续"),
        (Status::Unknown, "x结束跟踪"),
        (Status::Done, "Del移除记录"),
    ] {
        let mut app = online(true);
        let task = Task {
            op: Operation::Download,
            rule: Some("rule".into()),
            ..recovery::task(status)
        };
        snapshot(&mut app, 1, Account::Ready, vec![task]);
        app.rules = app_with_rule().rules;
        app.take_requests();
        key(&mut app, Char('2'));
        key(&mut app, Enter);
        for (w, h) in [(80, 24), (100, 30)] {
            let text = cells(&render(&mut app, w, h));
            for hint in ["Esc关闭", "同步规则资料", label] {
                assert!(text.contains(hint), "{hint} {text}");
            }
            assert!(!text.contains("复制路径") && !text.contains("批次"));
            assert_eq!(text.contains("s同步规则"), status != Status::Waiting);
            assert_eq!(text.contains("F10更多"), status == Status::Waiting);
            match status {
                Status::Running => assert!(text.contains("传输速度")),
                Status::Waiting | Status::Unknown => assert!(text.contains("写入结果待核实")),
                _ => {}
            }
        }
        key(&mut app, Char('b'));
        if status == Status::Waiting {
            key(&mut app, Char('s'));
            key(&mut app, F(10));
            let text = cells(&render(&mut app, 80, 24));
            for hint in ["提前u", "延后d", "同步规则s", "Esc上一步"] {
                assert!(text.contains(hint), "{hint} {text}");
            }
        }
        key(&mut app, Char('s'));
        assert_eq!(app.page, Page::Sync);
        assert!(app.dialogs.is_empty() && app.take_requests().is_empty());
    }
}

fn app_with_rule() -> App {
    let mut app = online(true);
    app.rules.push(Rule {
        id: "rule".into(),
        revision: 3,
        last_attempt: None,
        last_success: None,
        next_run: 0,
        last_error: None,
        issues: 1,
        breakdown: [1, 0, 0, 0, 0],
        delayed: [0; 3],
        stable_at: None,
        detail: String::new(),
        paused: false,
        spec: RuleSpec {
            name: "资料".into(),
            local: "/tmp".into(),
            cloud: "/同步".into(),
            upload: true,
            interval_minutes: 15,
            stable_for: 60,
            excludes: vec![],
        },
    });
    key(&mut app, Char('3'));
    app
}

#[test]
fn navigation_only_shows_nonzero_transfer_and_sync_status() {
    let mut app = app_with_rule();
    app.nav = true;
    for (w, h) in [(80, 24), (100, 30)] {
        for count in [0, 12, 0] {
            app.totals.running = count;
            app.rules[0].issues = count;
            let frame = render(&mut app, w, h);
            let buffer = frame.backend().buffer();
            for page in Page::NAV {
                let row = layout::hit(&app, Hit::Nav(page));
                let right: String = (row.right() - 6..row.right())
                    .map(|x| buffer[(x, row.y)].symbol())
                    .collect();
                let expected = match page {
                    Page::Transfers if count > 0 => "12",
                    Page::Sync if count > 0 => "! 12",
                    _ => "",
                };
                assert_eq!(right.trim(), expected, "{w}×{h} {}", page.title());
            }
        }
    }
}

#[test]
fn navigation_icons_and_labels_align_in_both_layouts() {
    use unicode_width::UnicodeWidthStr;
    let mut app = app_with_rule();
    app.nav = true;
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        for emoji in [true, false] {
            app.emoji = emoji;
            let frame = render(&mut app, w, h);
            let buffer = frame.backend().buffer();
            for page in Page::NAV {
                let row = layout::hit(&app, Hit::Nav(page));
                let x = row.x + 1;
                if emoji {
                    let icon: String = (x..x + 2)
                        .map(|col| buffer[(col, row.y)].symbol())
                        .collect();
                    assert_eq!(icon.trim().width(), 2, "{page:?}");
                    match page {
                        Page::Transfers => assert_eq!(icon.trim(), "🚀"),
                        Page::Sync => assert_eq!(icon.trim(), "🔄"),
                        Page::More => assert_eq!(icon.trim(), "✨"),
                        _ => {}
                    }
                }
                let label_x = x + if emoji { 3 } else { 0 };
                assert!(page.title().starts_with(buffer[(label_x, row.y)].symbol()));
            }
        }
    }
}

#[test]
fn sync_status_dots_are_independent_of_emoji_and_color_settings() {
    let mut app = app_with_rule();
    for emoji in [true, false] {
        app.emoji = emoji;
        for color in [true, false] {
            app.color = color;
            for (paused, status) in [(false, "●运行中"), (true, "○已暂停")] {
                app.rules[0].paused = paused;
                let text = cells(&render(&mut app, 80, 24));
                let row = text.lines().find(|line| line.contains("资料")).unwrap();
                assert!(row.contains(status), "{row}");
            }
        }
    }
}

#[test]
fn rule_edit_rescans_only_changed_scope_and_rejects_stale_drafts() {
    use KeyCode::Right;
    let mut app = app_with_rule();
    key(&mut app, Enter);
    app.take_requests();
    for k in [Char('e'), Down, Right, Enter, F(9), F(9)] {
        key(&mut app, k);
    }
    let writes = app.take_requests();
    let [
        Request::Write {
            id,
            write:
                Write::EditRule {
                    id: rule,
                    revision: 3,
                    spec,
                    plan: None,
                },
        },
    ] = writes.as_slice()
    else {
        panic!("只改间隔应直接提交一次");
    };
    assert_eq!(rule, "rule");
    assert_eq!(spec.interval_minutes, 5);
    assert_eq!(spec.name, "资料");
    app.receive(Event::Receipt {
        id: id.clone(),
        background: None,
        accepted: false,
        message: "保存失败".into(),
    });
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("保存失败") && text.contains("✓每5分钟"),
        "{text}"
    );
    app.rules[0].spec.name = "另一会话".into();
    key(&mut app, F(9));
    assert!(app.take_requests().is_empty());
    assert!(cells(&render(&mut app, 80, 24)).contains("已被其他会话修改"));
    key(&mut app, Esc);
    assert_eq!(app.dialogs.len(), 1);
}

#[test]
fn rule_edit_cancels_checks_and_saves_only_the_current_preview() {
    use KeyCode::Right;
    let mut app = app_with_rule();
    key(&mut app, Enter);
    app.take_requests();
    for k in [Char('e'), Right, Down, Enter, F(9)] {
        key(&mut app, k);
    }
    assert!(
        matches!(app.take_requests().as_slice(),[Request::PrepareRuleEdit{id,spec}] if id=="rule" && !spec.upload)
    );
    assert!(cells(&render(&mut app, 80, 24)).contains("重建同步基线，旧冲突处理和失败重试将失效"));
    key(&mut app, Esc);
    assert_eq!(app.dialogs.len(), 1);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::CancelPrepare]
    ));
    app.receive(Event::PrepareCancelled);
    for k in [Char('e'), Down, Down, Right, Down, Enter, F(9)] {
        key(&mut app, k);
    }
    assert!(
        matches!(app.take_requests().as_slice(),[Request::PrepareRuleEdit{id,spec}] if id=="rule" && spec.stable_for==10 && spec.upload)
    );
    let preview = |id: &str| {
        Event::Preview(Plan {
            id: id.into(),
            metrics: vec![],
            rows: vec![],
            offset: 0,
            summary: "空目录".into(),
            available: None,
        })
    };
    app.receive(preview("A"));
    key(&mut app, Down);
    key(&mut app, Enter);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Discard(plan),Request::PrepareRuleEdit{spec,..}] if plan=="A" && spec.stable_for==30)
    );
    app.receive(preview("B"));
    app.rules[0].revision += 1;
    key(&mut app, F(9));
    let writes = app.take_requests();
    assert!(
        matches!(writes.as_slice(),[Request::Write{write:Write::EditRule{id,revision:4,spec,plan:Some(plan)},..}] if id=="rule" && spec.stable_for==30 && plan=="B")
    );
    let [Request::Write { id, .. }] = writes.as_slice() else {
        unreachable!()
    };
    app.receive(Event::Receipt {
        id: id.clone(),
        background: None,
        accepted: false,
        message: "编辑预览已失效".into(),
    });
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("F9重新检查") && text.contains("✓30秒"),
        "{text}"
    );
    key(&mut app, F(9));
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Discard(plan), Request::PrepareRuleEdit {spec,..}] if plan=="B" && spec.stable_for==30)
    );
    app.receive(preview("C"));
    key(&mut app, F(9));
    let retry = app.take_requests();
    assert!(
        matches!(retry.as_slice(), [Request::Write{write:Write::EditRule{plan:Some(plan),..},..}] if plan=="C")
    );
    acknowledge(&mut app, &retry);
    assert_eq!(app.dialogs.len(), 1);
    assert!(cells(&render(&mut app, 80, 24)).contains("e编辑"));
}

#[test]
fn rule_issues_show_persistent_deferrals_only_from_the_requested_snapshot() {
    let mut app = app_with_rule();
    let task = Task {
        rule: Some("rule".into()),
        name: "占用.txt".into(),
        op: Operation::Upload,
        ..recovery::task(Status::Deferred)
    };
    app.tasks.push(task.clone());
    for code in [Enter, Char('i'), Char('e')] {
        key(&mut app, code);
    }
    assert_eq!(app.filtered_tasks().count(), 0);
    snapshot(&mut app, 1, Account::Ready, vec![task]);
    let text = cells(&render(&mut app, 100, 30));
    assert!(
        text.contains("持续暂缓") && text.contains("占用.txt"),
        "{text}"
    );
    app.rule_scope = None;
    assert_eq!(app.filtered_tasks().count(), 0);
}

#[test]
fn rule_detail_and_log_keep_actions_in_scope() {
    let mut app = app_with_rule();
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        assert!(cells(&render(&mut app, w, h)).contains("/tmp→cloud:/同步"));
    }
    key(&mut app, Enter);
    check_bounds(&mut app, 76, 22);
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("g立即同步i日志e编辑p暂停Del删除"), "{text}");
    key(&mut app, Char('i'));
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("b查看传输任务") && text.contains("e处理异常") && !text.contains("Del删除")
    );
    app.take_requests();
    for code in [Esc, Delete, Delete, Enter] {
        key(&mut app, code);
    }
    assert_eq!(app.dialogs.len(), 1);
    assert!(app.take_requests().is_empty());
    for code in [Char('i'), Char('e')] {
        key(&mut app, code);
    }
    assert!(app.dialogs.is_empty());
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Tasks(q)] if q.rule.as_deref()==Some("rule") && q.filter==crate::protocol::Filter::Unknown)
    );
    assert!(cells(&render(&mut app, 80, 24)).contains("传输·资料规则·待处理"));
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![Task {
            rule: Some("rule".into()),
            ..recovery::task(Status::Failed)
        }],
    );
    assert!(app.pending_tasks.is_none());
    app.totals.waiting = 1;
    app.totals.has_done = true;
    for code in [Char('p'), Char('x'), Char('c')] {
        assert!(!app.toolbar().iter().any(|(k, _)| *k == code));
        key(&mut app, code);
        assert!(app.take_requests().is_empty());
        assert!(app.dialogs.is_empty());
    }
    key(&mut app, Char('3'));
    key(&mut app, Char('2'));
    assert!(app.rule_scope.is_none());
    assert!(matches!(app.take_requests().as_slice(),[Request::Tasks(q)] if *q==Default::default()));
}

#[test]
fn default_download_validates_current_service_path_and_ignores_cancelled_requests() {
    let mut app = online(false);
    app.take_requests();
    for code in [Char('6'), Down, Enter] {
        key(&mut app, code);
    }
    let browse = |app: &mut App, expected: &str| {
        let requests = app.take_requests();
        let [
            Request::Browse {
                view,
                query: View::Local(path),
                page: 1,
                directory_id: None,
                ..
            },
        ] = requests.as_slice()
        else {
            panic!("应只浏览一次目录");
        };
        assert_eq!(path, expected);
        *view
    };
    let old = browse(&mut app, "");
    key(&mut app, F(9));
    key(&mut app, Esc);
    assert!(app.download_dir().is_empty() && app.take_requests().is_empty());
    key(&mut app, Enter);
    browse(&mut app, "");
    key(&mut app, F(8));
    app.input(Input::Paste("/service".into()));
    key(&mut app, Enter);
    let current = browse(&mut app, "/service");
    let response = |view| Event::Page {
        view,
        path: "/service/verified".into(),
        page: 1,
        items: vec![],
        more: false,
        total: Some(0),
    };
    app.receive(response(old));
    assert!(app.download_dir().is_empty());
    app.receive(Event::PageError {
        view: current,
        message: "目录不存在".into(),
    });
    assert!(cells(&render(&mut app, 80, 24)).contains("目录不存在"));
    key(&mut app, Enter);
    let view = browse(&mut app, "/service");
    app.receive(response(view));
    assert!(app.download_dir().is_empty());
    key(&mut app, F(9));
    assert_eq!(app.download_dir(), "/service/verified");
    assert!(cells(&render(&mut app, 80, 24)).contains("下载目录/service/verified›"));
    assert!(app.dialogs.is_empty());
    key(&mut app, Enter);
    browse(&mut app, "/service/verified");
}

#[test]
fn empty_picker_and_failed_first_page_keep_their_own_actions() {
    let mut app = online(true);
    let files = app.files.id;
    page(&mut app, files, 1, vec![item(1)], false);
    app.take_requests();
    key(&mut app, Char('d'));
    let requests = app.take_requests();
    let [Request::Browse { view, .. }] = requests.as_slice() else {
        panic!("应加载目录")
    };
    app.receive(Event::PageError {
        view: *view,
        message: "无权访问".into(),
    });
    assert!(cells(&render(&mut app, 80, 24)).contains("Enter重试"));
    key(&mut app, Enter);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Browse{view:id,page:1,..}] if id==view)
    );
    app.receive(Event::Page {
        view: *view,
        path: "/下载".into(),
        page: 1,
        items: vec![],
        more: false,
        total: Some(0),
    });
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("..上一级") && text.contains("没有子目录，可直接选用当前目录"));
}

#[test]
fn pasted_upload_sources_are_visible_together() {
    let mut app = online(true);
    key(&mut app, Char('u'));
    let view = match app.dialogs.last() {
        Some(Dialog::Picker(p)) => p.listing.id,
        _ => unreachable!(),
    };
    app.receive(Event::Page {
        view,
        path: "/工作区".into(),
        page: 1,
        items: vec![],
        more: false,
        total: Some(0),
    });
    key(&mut app, F(8));
    app.input(Input::Paste("/目录/一.txt\n/目录/二.txt".into()));
    check_bounds(&mut app, 74, 15);
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("/目录/一.txt") && text.contains("/目录/二.txt"));
    key(&mut app, F(8));
    assert!(cells(&render(&mut app, 80, 24)).contains("只能输入一条路径"));
    key(&mut app, F(9));
    key(&mut app, F(7));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("已选2项") && text.contains("/目录/一.txt"));
    click(&mut app, Hit::PickerCheck(0));
    key(&mut app, Esc);
    assert!(
        matches!(app.dialogs.last(),Some(Dialog::Picker(p)) if p.chosen.is_none() && p.selected.len()==1 && p.selected[0].path=="/目录/二.txt")
    );
}

#[test]
fn rule_direction_opens_source_then_target() {
    for (code, upload) in [('u', true), ('d', false)] {
        let mut app = online(true);
        app.take_requests();
        for keycode in [Char('3'), Char('n'), Char(code)] {
            key(&mut app, keycode);
        }
        let requests = app.take_requests();
        let [Request::Browse { view, query, .. }] = requests.as_slice() else {
            panic!()
        };
        assert_eq!(matches!(query, View::Local(_)), upload);
        page(&mut app, *view, 1, vec![], false);
        assert!(cells(&render(&mut app, 80, 24)).contains("选择来源目录"));
        key(&mut app, KeyCode::F(9));
        assert!(
            matches!(app.take_requests().as_slice(),[Request::Browse{query,..}] if matches!(query,View::Local(_))!=upload)
        );
    }
}

#[test]
fn single_failed_task_has_no_batch_shortcut_and_retries_only_itself() {
    let mut app = online(true);
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Failed)],
    );
    key(&mut app, Char('2'));
    key(&mut app, Enter);
    app.take_requests();
    let text = cells(&render(&mut app, 80, 24));
    assert!(!text.contains("管理同批任务") && !text.contains("i记录"));
    key(&mut app, Char('b'));
    assert!(matches!(app.dialogs.last(), Some(Dialog::Text { title, .. }) if title == "任务详情"));
    key(&mut app, Char('r'));
    assert!(matches!(app.take_requests().as_slice(), [Request::Write {
        write: Write::Control { scope: Scope::Task(id), action: Action::Retry, .. }, ..
    }] if id == "task"));
}

#[test]
fn waiting_menu_preserves_detail_and_never_reorders_a_completed_task() {
    let mut app = online(true);
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Waiting)],
    );
    key(&mut app, Char('2'));
    app.take_requests();
    key(&mut app, Enter);
    let text = cells(&render(&mut app, 80, 24));
    for label in ["F10更多", "p暂停", "Del取消任务"] {
        assert!(text.contains(label), "{label} {text}");
    }
    for code in [Char('u'), Char('d'), KeyCode::Right, Enter, Down, Esc] {
        key(&mut app, code);
    }
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Text { button: 1, .. })
    ));
    key(&mut app, F(10));
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("提前u") && !text.contains("同步规则"));
    snapshot(
        &mut app,
        1,
        Account::Ready,
        vec![recovery::task(Status::Done)],
    );
    assert!(matches!(
        app.dialogs.as_slice(),
        [Dialog::Text { button: 0, .. }]
    ));
    key(&mut app, Char('u'));
    assert!(
        !app.take_requests()
            .iter()
            .any(|r| matches!(r, Request::Write { .. }))
    );
    key(&mut app, Delete);
    let text = cells(&render(&mut app, 80, 24));
    assert!(text.contains("仅移除记录，保留文件") && text.contains("Esc取消"));
    key(&mut app, Delete);
    key(&mut app, Enter);
    assert!(app.take_requests().is_empty());
}

#[test]
fn quit_defaults_to_the_client_only_on_explicit_connections() {
    use super::super::app::Quit;
    let mut local = online(true);
    key(&mut local, Char('q'));
    assert_eq!(local.quit, Some(Quit::Server));
    assert!(local.dialogs.is_empty());

    let mut remote = online(false);
    key(&mut remote, Char('q'));
    let text = cells(&render(&mut remote, 80, 24));
    assert!(text.contains("c仅退出客户端") && text.contains("s同时退出服务端"));
    key(&mut remote, Enter);
    assert_eq!(remote.quit, Some(Quit::Client));

    let mut remote = online(false);
    remote.totals.waiting = 3;
    key(&mut remote, Char('q'));
    render(&mut remote, 80, 24);
    click(&mut remote, Hit::DialogButton(2));
    let text = cells(&render(&mut remote, 80, 24));
    assert!(text.contains("所有会话都会断开") && text.contains("排队3项"));
    assert!(text.contains("Esc上一步") && text.contains("y确认退出"));
    key(&mut remote, Char('s'));
    key(&mut remote, Enter);
    assert!(remote.quit.is_none() && remote.dialogs.len() == 1);
    key(&mut remote, Esc);
    assert!(remote.quit.is_none() && remote.dialogs.is_empty());
    key(&mut remote, Char('q'));
    key(&mut remote, Char('s'));
    key(&mut remote, Char('y'));
    assert_eq!(remote.quit, Some(Quit::Server));
}

#[test]
fn task_menu_keeps_the_failed_action_focused_until_retry_succeeds() {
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
    let requests = app.take_requests();
    let [
        Request::Write {
            id,
            write:
                Write::Control {
                    action: Action::Down,
                    ..
                },
        },
    ] = requests.as_slice()
    else {
        panic!("预期延后请求")
    };
    app.receive(Event::Receipt {
        id: id.clone(),
        accepted: false,
        background: None,
        message: "延后失败".into(),
    });
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("›延后d") && text.contains("延后失败"),
        "{text}"
    );
    key(&mut app, Enter);
    let retry = app.take_requests();
    assert!(matches!(
        retry.as_slice(),
        [Request::Write {
            write: Write::Control {
                action: Action::Down,
                ..
            },
            ..
        }]
    ));
    acknowledge(&mut app, &retry);
    assert!(app.dialogs.is_empty());
    assert_eq!(
        cells(&render(&mut app, 80, 24)).matches("已接收").count(),
        1
    );
}

#[test]
fn quit_lists_running_rules_and_keeps_the_impact_visible() {
    let mut app = app_with_rule();
    let mut paused = app.rules[0].clone();
    paused.paused = true;
    paused.spec.name = "停用".into();
    app.rules.push(paused);
    key(&mut app, Char('q'));
    let text = cells(&render(&mut app, 80, 24));
    for label in [
        "退出cloud139",
        "以下同步任务正在运行中：",
        "•资料",
        "退出后，自动同步将暂停",
        "Esc取消",
        "y确认退出",
    ] {
        assert!(text.contains(label), "{text}");
    }
    for label in ["•停用", "0项", "传输任务", "127.0.0.1", "服务端", "会话"] {
        assert!(!text.contains(label), "{text}");
    }
    key(&mut app, Enter);
    assert!(app.quit.is_none() && app.dialogs.is_empty());
    for i in 1..=30 {
        let mut rule = app.rules[0].clone();
        rule.spec.name = format!("备份{i}");
        app.rules.push(rule);
    }
    app.totals.waiting = 3;
    key(&mut app, Char('q'));
    for (w, h) in [(80, 24), (100, 30)] {
        for _ in 0..32 {
            key(&mut app, Down);
        }
        let text = cells(&render(&mut app, w, h));
        for label in [
            "排队3项",
            "•备份30",
            "↑↓滚动",
            "传输和自动同步将暂停",
            "y确认退出",
        ] {
            assert!(text.contains(label), "{text}");
        }
    }
    key(&mut app, Esc);
    app.rules.iter_mut().for_each(|r| r.paused = true);
    app.totals.waiting = 0;
    key(&mut app, Char('q'));
    assert_eq!(app.quit, Some(super::super::app::Quit::Server));
}

#[test]
fn quit_paused_transfers_keep_their_status() {
    let mut app = online(true);
    app.totals.paused = 2;
    key(&mut app, Char('q'));
    let text = cells(&render(&mut app, 80, 24));
    assert!(
        text.contains("已暂停2项") && text.contains("任务记录将保留"),
        "{text}"
    );
    assert!(!text.contains("同步将暂停") && !text.contains("进行中0项"));
}
