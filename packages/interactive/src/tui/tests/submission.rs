mod failures;

use super::*;
use crate::protocol::{PLAN_PAGE, PlanKind, PlanMetric};
use crossterm::event::KeyCode::{Char, Delete, Enter, Esc, F, Right};

fn row(source: Item, target: String) -> PlanRow {
    PlanRow {
        source,
        target,
        decision: Decision::Apply,
        choices: vec![Decision::Apply, Decision::Skip],
        note: String::new(),
    }
}

fn plan(rows: Vec<PlanRow>) -> Plan {
    let metrics = rows
        .iter()
        .map(|r| PlanMetric {
            decision: r.decision.clone(),
            conflict: r.decision == Decision::Skip,
            parent: None,
            size: r.source.size,
            kind: if r.source.dir {
                PlanKind::Directory
            } else {
                PlanKind::File
            },
        })
        .collect();
    Plan {
        id: "plan".into(),
        rows: rows.into_iter().take(PLAN_PAGE).collect(),
        metrics,
        offset: 0,
        summary: String::new(),
        available: None,
    }
}

fn files(n: usize) -> App {
    let mut app = online(true);
    let view = app.files.id;
    page(&mut app, view, 1, (0..n).map(item).collect(), false);
    app.take_requests();
    app
}

fn select_target(app: &mut App, code: char) {
    key(app, Char(code));
    let requests = app.take_requests();
    let [Request::Browse { view, .. }] = requests.as_slice() else {
        panic!("未打开选择器")
    };
    app.receive(Event::Page {
        view: *view,
        path: "/目标".into(),
        page: 1,
        items: vec![],
        more: false,
        total: None,
    });
    key(app, F(9));
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Prepare(_)]
    ));
    assert!(matches!(app.dialogs.last(), Some(Dialog::Checking(_))));
}

#[test]
fn upload_review_uses_the_same_order_for_layout_focus_and_activation() {
    use KeyCode::{BackTab, Left, Tab};
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut app = files(0);
        app.color = true;
        app.input(Input::Paste("报告.txt".into()));
        let requests = app.take_requests();
        let [Request::Prepare(draft)] = requests.as_slice() else {
            panic!("应先检查上传来源");
        };
        app.receive(Event::Preview(plan(vec![row(
            draft.sources[0].clone(),
            "/报告.txt".into(),
        )])));
        let check = |app: &mut App, selected: usize| {
            let screen = render(app, w, h);
            let buttons: Vec<_> = app
                .hits
                .iter()
                .filter_map(|(rect, hit)| match hit {
                    Hit::DialogButton(i) => Some((*i, *rect)),
                    _ => None,
                })
                .collect();
            assert_eq!(buttons.len(), 4);
            let x = (w - 74) / 2;
            assert_eq!(buttons[0].1.x, x + 3);
            assert_eq!(buttons[3].1.right(), x + 71);
            for (i, (index, rect)) in buttons.iter().enumerate() {
                assert_eq!(*index, i);
                assert_eq!(rect.y, buttons[0].1.y);
                if i > 0 {
                    assert!(buttons[i - 1].1.right() < rect.x);
                }
                let bg = screen.backend().buffer()[(rect.x, rect.y)].bg;
                assert_eq!(bg == Color::Rgb(250, 250, 250), i == selected);
            }
        };
        check(&mut app, 0);
        for (code, index) in [
            (Right, 1),
            (Tab, 2),
            (Left, 1),
            (BackTab, 0),
            (Tab, 1),
            (Right, 2),
        ] {
            key(&mut app, code);
            check(&mut app, index);
        }
        assert!(app.take_requests().is_empty());
        match w {
            80 => key(&mut app, Enter),
            100 => click(&mut app, Hit::DialogButton(2)),
            _ => key(&mut app, Char('t')),
        }
        assert!(matches!(
            app.take_requests().as_slice(),
            [Request::Browse {
                query: View::Directory(_),
                ..
            }]
        ));
    }
}

#[test]
fn drop_previews_current_directory_and_only_explicit_confirmation_uploads() {
    for confirm in [false, true] {
        let mut app = files(0);
        app.files.query = View::Directory("/新建的".into());
        let path = std::env::current_dir().unwrap().join("会议 记录.docx");
        app.input(Input::Paste(format!("\"{}\"\n", path.display())));
        let requests = app.take_requests();
        let [Request::Prepare(draft)] = requests.as_slice() else {
            panic!("拖入后应直接检查上传来源");
        };
        assert_eq!(draft.op, Operation::Upload);
        assert_eq!(draft.target, "/新建的");
        assert_eq!(draft.sources.len(), 1);
        assert_eq!(draft.sources[0].path, path.to_string_lossy());
        assert!(matches!(app.dialogs.as_slice(), [Dialog::Checking(_)]));
        app.receive(Event::Preview(plan(vec![row(
            draft.sources[0].clone(),
            "/新建的/会议 记录.docx".into(),
        )])));
        let text = cells(&render(&mut app, 80, 24));
        assert!(
            text.contains("确认上传")
                && text.contains("上传到/新建的")
                && text.contains("y上传1项")
        );
        assert!(app.take_requests().is_empty());
        if confirm {
            key(&mut app, Char('y'));
            key(&mut app, Char('y'));
            assert!(matches!(app.take_requests().as_slice(), [Request::Write {
                write: Write::Commit { plan, decisions }, ..
            }] if plan == "plan" && decisions == &[Decision::Apply]));
        } else {
            key(&mut app, Enter);
            assert!(matches!(
                app.take_requests().as_slice(),
                [Request::Discard(_)]
            ));
            assert!(app.dialogs.is_empty());
        }
    }
}

#[test]
fn drop_groups_quoted_and_escaped_paths_and_deduplicates_before_confirmation() {
    let base = std::env::current_dir().unwrap();
    let file = base.join("会议 记录.txt");
    let folder = base.join("资料 目录");
    let escaped = file.to_string_lossy().replace(' ', "\\ ");
    for confirm in [false, true] {
        let mut app = files(0);
        app.files.query = View::Directory("/目标".into());
        app.input(Input::Paste(format!(
            "'{}' \"{}\"\r\n{escaped}\r\n",
            file.display(),
            folder.display()
        )));
        let requests = app.take_requests();
        let [Request::Prepare(draft)] = requests.as_slice() else {
            panic!("多项拖入只应发出一次预览请求");
        };
        assert_eq!(draft.op, Operation::Upload);
        assert_eq!(draft.target, "/目标");
        assert_eq!(draft.sources.len(), 2);
        assert_eq!(draft.sources[0].path, file.to_string_lossy());
        assert_eq!(draft.sources[1].path, folder.to_string_lossy());
        let mut directory = draft.sources[1].clone();
        directory.dir = true;
        app.receive(Event::Preview(plan(vec![
            row(draft.sources[0].clone(), "/目标/会议 记录.txt".into()),
            row(directory, "/目标/资料 目录".into()),
        ])));
        assert!(app.take_requests().is_empty());
        if confirm {
            key(&mut app, Char('y'));
            assert!(matches!(app.take_requests().as_slice(), [Request::Write {
                write: Write::Commit { plan, decisions }, ..
            }] if plan == "plan" && decisions == &[Decision::Apply, Decision::Apply]));
        } else {
            key(&mut app, Esc);
            assert!(matches!(
                app.take_requests().as_slice(),
                [Request::Discard(_)]
            ));
            assert!(app.dialogs.is_empty());
        }
    }
}

#[test]
fn drop_with_invalid_tail_never_submits_a_partial_batch() {
    for tail in ["\"未闭合", "file://remote/other", "错误\t路径"] {
        let mut app = files(0);
        app.input(Input::Paste(format!("\"有效 文件.txt\"\r\n{tail}")));
        assert!(app.take_requests().is_empty());
        assert!(app.dialogs.is_empty());
        app.input(Input::Paste("重试.txt".into()));
        assert!(
            matches!(app.take_requests().as_slice(), [Request::Prepare(draft)]
            if draft.sources.len() == 1 && draft.sources[0].name == "重试.txt")
        );
    }
}

#[test]
fn drop_from_search_asks_only_for_a_cloud_destination() {
    let mut app = files(0);
    app.files.query = View::Search {
        path: "/".into(),
        keyword: "会议".into(),
    };
    app.input(Input::Paste("会议.txt".into()));
    let requests = app.take_requests();
    let [
        Request::Browse {
            view,
            query: View::Directory(_),
            ..
        },
    ] = requests.as_slice()
    else {
        panic!("搜索页拖入后应先选择云端目录");
    };
    app.receive(Event::Page {
        view: *view,
        path: "/资料".into(),
        page: 1,
        items: vec![],
        more: false,
        total: Some(0),
    });
    key(&mut app, F(9));
    assert!(
        matches!(app.take_requests().as_slice(), [Request::Prepare(d)]
        if d.op == Operation::Upload && d.target == "/资料" && d.sources[0].name == "会议.txt")
    );
}

#[test]
fn mkdir_keeps_input_until_accepted_and_rechecks_after_rejection() {
    let mut app = files(0);
    key(&mut app, Char('n'));
    app.input(Input::Paste("项目".into()));
    let preview = plan(vec![row(
        Item {
            name: "项目".into(),
            dir: true,
            ..Default::default()
        },
        "/项目".into(),
    )]);
    for accepted in [false, true] {
        key(&mut app, Enter);
        assert!(cells(&render(&mut app, 80, 24)).contains("正在核实目标名称"));
        assert!(
            matches!(app.take_requests().as_slice(), [Request::Prepare(d)] if d.target == "/项目")
        );
        app.receive(Event::Preview(preview.clone()));
        let requests = app.take_requests();
        let [
            Request::Write {
                id,
                write: Write::Commit { decisions, .. },
            },
        ] = requests.as_slice()
        else {
            panic!("应直接提交")
        };
        assert_eq!(decisions, &[Decision::Apply]);
        app.receive(Event::Receipt {
            background: None,
            id: "其他".into(),
            accepted: true,
            message: "已接收".into(),
        });
        for code in [Enter, F(9), Esc, Char('q')] {
            key(&mut app, code);
        }
        assert!(cells(&render(&mut app, 80, 24)).contains("正在提交"));
        assert!(app.hits.is_empty() && app.quit.is_none() && app.take_requests().is_empty());
        app.receive(Event::Receipt {
            background: None,
            id: id.clone(),
            accepted,
            message: if accepted {
                "已创建"
            } else {
                "服务繁忙"
            }
            .into(),
        });
        if !accepted {
            assert!(matches!(app.dialogs.last(), Some(Dialog::Input {value, ..}) if value=="项目"));
            assert!(cells(&render(&mut app, 80, 24)).contains("服务繁忙"));
            assert!(matches!(
                app.take_requests().as_slice(),
                [Request::Discard(_)]
            ));
        }
    }
    assert!(app.dialogs.is_empty());
}

#[test]
fn copy_and_move_only_commit_matching_uncontested_plans() {
    for code in ['c', 'v'] {
        let mut app = files(1);
        select_target(&mut app, code);
        let mut entry = row(item(0), format!("/目标/{}", item(0).name));
        app.receive(Event::Preview(plan(vec![entry.clone()])));
        let requests = app.take_requests();
        assert!(
            matches!(requests.as_slice(),[Request::Write { write:Write::Commit{decisions,..},.. }] if decisions==&[Decision::Apply])
        );
        acknowledge(&mut app, &requests);
        assert!(app.dialogs.is_empty());

        select_target(&mut app, code);
        entry.decision = Decision::Skip;
        entry.choices = vec![Decision::Skip, Decision::KeepBoth];
        app.receive(Event::Preview(plan(vec![entry])));
        assert!(matches!(
            app.dialogs.last(),
            Some(Dialog::Review { button: 0, .. })
        ));
        assert!(app.take_requests().is_empty());
        key(&mut app, Char(' '));
        key(&mut app, Right);
        key(&mut app, Enter);
        let requests = app.take_requests();
        let [Request::Write { id, .. }] = requests.as_slice() else {
            panic!("未提交冲突决策")
        };
        app.receive(Event::Receipt {
            background: None,
            id: id.clone(),
            accepted: false,
            message: "提交失败".into(),
        });
        assert!(cells(&render(&mut app, 80, 24)).contains("提交失败"));
        assert!(
            matches!(app.dialogs.last(),Some(Dialog::Review {button:0,decisions,..}) if decisions==&[Decision::KeepBoth])
        );
        key(&mut app, Char('y'));
        assert!(app.take_requests().is_empty());
        click(&mut app, Hit::DialogButton(1));
        assert!(matches!(
            app.take_requests().as_slice(),
            [Request::Discard(_), Request::Prepare(_)]
        ));
        app.receive(Event::Preview(plan(vec![row(
            item(0),
            format!("/目标/{}", item(0).name),
        )])));
        assert!(matches!(
            app.dialogs.last(),
            Some(Dialog::Review { button: 0, .. })
        ));
        assert!(app.take_requests().is_empty());
    }
}

#[test]
fn batch_move_checks_later_pages_before_writing() {
    let mut app = files(PLAN_PAGE + 1);
    app.files.checked = app.files.items.iter().map(|i| i.id.clone()).collect();
    select_target(&mut app, 'v');
    let rows: Vec<_> = app
        .files
        .items
        .iter()
        .map(|i| row(i.clone(), format!("/目标/{}", i.name)))
        .collect();
    app.receive(Event::Preview(plan(rows.clone())));
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::PreviewPage {
            offset: PLAN_PAGE,
            ..
        }]
    ));
    let mut last = rows[PLAN_PAGE].clone();
    last.source.id = "替换后的条目".into();
    app.receive(Event::PreviewPage {
        plan: "plan".into(),
        offset: PLAN_PAGE,
        rows: vec![last],
    });
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Discard(_)]
    ));
    assert!(matches!(app.dialogs.last(), Some(Dialog::Picker(_))));
    key(&mut app, F(9));
    app.take_requests();
    app.receive(Event::Preview(plan(rows.clone())));
    app.take_requests();
    app.receive(Event::PreviewPage {
        plan: "plan".into(),
        offset: PLAN_PAGE,
        rows: rows[PLAN_PAGE..].to_vec(),
    });
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Write{write:Write::Commit{decisions,..},..}] if decisions.len()==PLAN_PAGE+1)
    );
}

#[test]
fn checking_source_lists_follow_terminal_spacing() {
    let mut app = files(3);
    app.files.checked = app.files.items.iter().map(|i| i.id.clone()).collect();
    key(&mut app, Delete);
    // 避免匹配到弹窗上方主列表中的同名条目。
    app.files.items.clear();
    for op in [
        Operation::Remove,
        Operation::Copy,
        Operation::Upload,
        Operation::Download,
    ] {
        let Some(Dialog::Checking(check)) = app.dialogs.last_mut() else {
            panic!("未进入检查弹窗");
        };
        check.draft.op = op;
        assert_row_spacing(
            &mut app,
            &["我的文件0.txt", "我的文件1.txt", "我的文件2.txt"],
        );
    }
}

#[test]
fn removal_checks_are_modal_and_retryable_without_reselecting() {
    let mut app = files(1);
    key(&mut app, Delete);
    app.take_requests();
    let screen = cells(&render(&mut app, 80, 24));
    assert!(screen.contains("正在核实云端条目") && screen.contains(&item(0).name));
    for code in [Right, Enter, Delete, F(9), Char('2')] {
        key(&mut app, code);
    }
    assert!(app.take_requests().is_empty() && app.page == Page::Files);
    app.receive(Event::Error("网络异常".into()));
    assert!(cells(&render(&mut app, 80, 24)).contains("网络异常"));
    click(&mut app, Hit::Key(F(9)));
    assert!(
        matches!(app.take_requests().as_slice(), [Request::Prepare(d)] if d.sources==[item(0)])
    );
    key(&mut app, Esc);
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::CancelPrepare]
    ));
    app.receive(Event::Preview(plan(vec![row(item(0), item(0).path)])));
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Discard(_)]
    ));
}

#[test]
fn failed_upload_check_preserves_selection_and_target() {
    let mut app = files(1);
    key(&mut app, Char('u'));
    let requests = app.take_requests();
    let [Request::Browse { view, .. }] = requests.as_slice() else {
        panic!("未打开上传来源")
    };
    page(&mut app, *view, 1, vec![item(0)], false);
    key(&mut app, Char(' '));
    key(&mut app, F(9));
    let first = app.take_requests();
    assert!(matches!(first.as_slice(), [Request::Prepare(_)]));
    app.receive(Event::Error("来源不可读".into()));
    assert!(cells(&render(&mut app, 80, 24)).contains("来源不可读"));
    assert!(
        matches!(app.dialogs.last(),Some(Dialog::Picker(p)) if p.selected==[item(0)] && p.cloud_target.as_deref()==Some("/"))
    );
    key(&mut app, F(9));
    assert!(matches!(app.take_requests().as_slice(),[Request::Prepare(d)] if d.sources==[item(0)]));
    app.receive(Event::Preview(plan(vec![row(item(0), item(0).path)])));
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Review { button: 0, .. })
    ));
    assert!(app.take_requests().is_empty());
}

#[test]
fn sync_preview_failure_and_cancel_return_to_the_rule_draft() {
    let mut app = files(0);
    for code in [Char('3'), Char('n'), Right, Enter] {
        key(&mut app, code);
    }
    for _ in 0..2 {
        let requests = app.take_requests();
        let [Request::Browse { view, .. }] = requests.as_slice() else {
            panic!("应打开规则目录选择器")
        };
        page(&mut app, *view, 1, vec![], false);
        key(&mut app, F(9));
    }
    let requests = app.take_requests();
    let [Request::Prepare(draft)] = requests.as_slice() else {
        panic!("应先预览规则")
    };
    assert!(
        matches!(&draft.op, Operation::Sync(rule) if rule.name=="本地到云端" && rule.excludes==[crate::sync::MAC,crate::sync::WINDOWS])
    );
    assert!(cells(&render(&mut app, 80, 24)).contains("正在比较本地与云端"));
    app.receive(Event::Error("目录不可读".into()));
    assert!(cells(&render(&mut app, 80, 24)).contains("目录不可读"));
    for submit in [false, true] {
        key(&mut app, F(9));
        assert!(
            matches!(app.take_requests().as_slice(), [Request::Prepare(retry)] if retry==draft)
        );
        app.receive(Event::Preview(plan(vec![row(item(0), item(0).path)])));
        if submit {
            let text = cells(&render(&mut app, 80, 24));
            assert!(
                text.contains("a高级") && text.contains("y立即创建"),
                "{text}"
            );
            key(&mut app, Char('y'));
            let requests = app.take_requests();
            assert!(matches!(
                requests.as_slice(),
                [Request::Write {
                    write: Write::CreateRule { .. },
                    ..
                }]
            ));
            acknowledge(&mut app, &requests);
            assert!(app.dialogs.is_empty());
        } else {
            key(&mut app, Esc);
            assert!(matches!(
                app.take_requests().as_slice(),
                [Request::Discard(_)]
            ));
            assert!(matches!(app.dialogs.last(), Some(Dialog::Picker(_))));
        }
    }
}

#[test]
fn download_review_groups_paths_and_cancel_discards_the_plan() {
    let mut app = files(1);
    let source = Item {
        path: "/项目/报告.txt".into(),
        name: "报告.txt".into(),
        size: Some(4400),
        ..item(0)
    };
    select_target(&mut app, 'd');
    let Some(Dialog::Checking(check)) = app.dialogs.last_mut() else {
        unreachable!()
    };
    check.draft.sources = vec![source.clone()];
    check.draft.target = r"\\?\C:\资料".into();
    let checking = cells(&render(&mut app, 80, 24));
    let first = row(source, r"\\?\C:\资料\报告.txt".into());
    let mut preview = plan(vec![first]);
    preview.available = Some(1024);
    app.receive(Event::Preview(preview));
    let text = cells(&render(&mut app, 80, 24));
    for label in ["来源/项目", r"下载到C:\资料"] {
        let line = |s: &str| s.lines().position(|line| line.contains(label)).unwrap();
        assert_eq!(line(&checking), line(&text));
    }
    assert_eq!(text.matches("报告.txt").count(), 1);
    assert!(text.contains("›报告.txt新增") && text.contains("下载1项·预计4.3KB可用1KB"));
    assert!(!text.contains("Space") && !text.contains("冲突0") && !text.contains(r"\\?\"));
    click(&mut app, Hit::DialogButton(0));
    assert!(matches!(
        app.take_requests().as_slice(),
        [Request::Discard(_)]
    ));
}

#[test]
fn download_rows_keep_distinct_paths_sizes_and_hit_areas_on_resize() {
    let mut app = files(1);
    select_target(&mut app, 'd');
    let sources = [
        "/甲/笔记.txt".to_owned(),
        format!("/乙/{}数据.csv", "目录".repeat(30)),
    ]
    .map(|path| Item {
        name: path.rsplit('/').next().unwrap().into(),
        path,
        size: Some(1024),
        ..Item::default()
    });
    let Some(Dialog::Checking(check)) = app.dialogs.last_mut() else {
        unreachable!()
    };
    check.draft.sources = sources.to_vec();
    app.receive(Event::Preview(plan(
        sources
            .into_iter()
            .map(|item| {
                let target = format!("/目标/{}", item.name);
                row(item, target)
            })
            .collect(),
    )));
    for (w, h, stride) in [(100, 30, 2), (80, 24, 1)] {
        let text = cells(&render(&mut app, w, h));
        assert!(text.contains("来源多个目录") && text.contains("/甲/笔记.txt1KB新增"));
        assert!(text.contains("…") && text.contains("数据.csv1KB新增"));
        let hit = |index| {
            app.hits
                .iter()
                .find(|(_, hit)| *hit == Hit::PlanRow(index))
                .unwrap()
                .0
        };
        assert_eq!(hit(0).height, 1);
        assert_eq!(hit(1).y - hit(0).y, stride);
    }
    click(&mut app, Hit::PlanRow(1));
    assert!(matches!(app.dialogs.last(), Some(Dialog::Review {cursor, ..}) if cursor.index == 1));
}

#[test]
fn review_only_changes_actionable_conflicts() {
    use crate::protocol::RuleSpec;
    for op in [
        Operation::Upload,
        Operation::Download,
        Operation::Remove,
        Operation::Restore,
        Operation::Purge,
        Operation::Copy,
        Operation::Move,
        Operation::Mkdir,
        Operation::Rename,
        Operation::Sync(RuleSpec {
            name: "同步".into(),
            local: "/本地".into(),
            cloud: "/云端".into(),
            upload: true,
            interval_minutes: 15,
            stable_for: 60,
            excludes: vec![],
        }),
    ] {
        let mut app = files(1);
        let source = item(0);
        app.dialogs.push(Dialog::Review {
            draft: Draft {
                op: op.clone(),
                sources: vec![source.clone()],
                target: "/目标".into(),
            },
            plan: plan(vec![row(source, "/目标/文件".into())]),
            conflict_task: None,
            decisions: vec![Decision::Apply],
            summary: None,
            loading: None,
            cursor: Default::default(),
            button: 1,
        });
        let before = cells(&render(&mut app, 80, 24));
        assert!(!before.contains("Space"), "{op:?}");
        key(&mut app, Char(' '));
        assert_eq!(cells(&render(&mut app, 80, 24)), before, "{op:?}");
        click(&mut app, Hit::PlanRow(0));
        click(&mut app, Hit::PlanRow(0));
        assert!(
            matches!(app.dialogs.last(), Some(Dialog::Review { decisions, button: 1, .. })
            if decisions == &[Decision::Apply]),
            "{op:?}"
        );
        key(&mut app, Char('y'));
        assert!(
            matches!(app.take_requests().as_slice(),
            [Request::Write { write: Write::Commit { decisions, .. }|Write::CreateRule{decisions,..}, .. }]
            if decisions == &[Decision::Apply]),
            "{op:?}"
        );
    }
}

#[test]
fn sync_recheck_without_conflict_keeps_the_verified_action() {
    for decision in [Decision::Apply, Decision::Skip] {
        let mut app = files(1);
        let mut preview = plan(vec![row(item(0), "/目标/文件".into())]);
        // 服务复核后目标已消失或两端已一致，原任务有冲突不代表新计划仍有冲突。
        preview.rows[0].decision = decision.clone();
        preview.metrics[0].decision = decision.clone();
        app.dialogs.push(Dialog::Review {
            draft: Draft {
                op: Operation::Upload,
                sources: vec![],
                target: "/目标".into(),
            },
            plan: preview,
            conflict_task: Some("原任务".into()),
            decisions: vec![decision.clone()],
            summary: None,
            loading: None,
            cursor: Default::default(),
            button: 0,
        });
        let text = cells(&render(&mut app, 100, 30));
        assert!(!text.contains("Space") && !text.contains("数字键选择"));
        for code in [Char(' '), KeyCode::Down, Char('1'), Char('2')] {
            key(&mut app, code);
            assert!(
                matches!(app.dialogs.last(), Some(Dialog::Review { decisions, .. })
                if decisions == std::slice::from_ref(&decision))
            );
        }
    }
}

#[test]
fn download_hint_only_appears_for_actionable_conflicts_on_this_page() {
    let mut app = files(1);
    select_target(&mut app, 'd');
    let mut locked = row(item(1), "/目标/目录".into());
    locked.decision = Decision::Skip;
    locked.choices = vec![Decision::Skip];
    let mut conflict = row(item(2), "/目标/文件".into());
    conflict.decision = Decision::Skip;
    conflict.choices = vec![Decision::Skip, Decision::Overwrite];
    let mut rows = vec![row(item(0), "/目标/文件".into()); PLAN_PAGE];
    rows[0] = locked;
    rows.push(conflict.clone());
    let preview = plan(rows);
    app.receive(Event::Preview(preview));
    assert!(!cells(&render(&mut app, 80, 24)).contains("Space"));
    key(&mut app, KeyCode::End);
    app.receive(Event::PreviewPage {
        plan: "plan".into(),
        offset: PLAN_PAGE,
        rows: vec![conflict],
    });
    key(&mut app, KeyCode::Down);
    assert!(cells(&render(&mut app, 80, 24)).contains("Space切换冲突处理"));
    key(&mut app, Char(' '));
    key(&mut app, KeyCode::Home);
    assert!(!cells(&render(&mut app, 80, 24)).contains("Space"));
    key(&mut app, Char(' '));
    app.take_requests();
    key(&mut app, Char('y'));
    assert!(matches!(app.take_requests().as_slice(),
        [Request::Write { write: Write::Commit { decisions, .. }, .. }]
        if decisions[0] == Decision::Skip && decisions[PLAN_PAGE] == Decision::Overwrite));
}

#[test]
fn download_shortcut_only_confirms_a_ready_review_once() {
    use crossterm::event::KeyEventKind;
    let mut app = files(1);
    select_target(&mut app, 'd');
    key(&mut app, Char('y'));
    assert!(app.take_requests().is_empty());
    app.receive(Event::Preview(plan(vec![row(
        item(0),
        "/目标/文件".into(),
    )])));
    for (w, h) in [(80, 24), (100, 30)] {
        let text = cells(&render(&mut app, w, h));
        assert!(text.contains("y开始下载") && text.contains("Esc取消"));
    }
    for (modifiers, kind) in [
        (KeyModifiers::NONE, KeyEventKind::Repeat),
        (KeyModifiers::NONE, KeyEventKind::Release),
        (KeyModifiers::CONTROL, KeyEventKind::Press),
        (KeyModifiers::ALT, KeyEventKind::Press),
    ] {
        app.input(Input::Key(KeyEvent::new_with_kind(
            Char('y'),
            modifiers,
            kind,
        )));
    }
    app.input(Input::Paste("y".into()));
    key(&mut app, F(9));
    assert!(app.take_requests().is_empty());
    assert!(matches!(
        app.dialogs.last(),
        Some(Dialog::Review { button: 0, .. })
    ));
    key(&mut app, Char('y'));
    key(&mut app, Char('y'));
    key(&mut app, Enter);
    assert!(
        matches!(app.take_requests().as_slice(),[Request::Write {write:Write::Commit {plan,decisions},..}] if plan=="plan" && decisions==&[Decision::Apply])
    );
}

#[test]
fn preview_counts_distinguish_empty_plans_skips_and_empty_files() {
    let mut app = files(1);
    let sync = Operation::Sync(crate::protocol::RuleSpec {
        name: "资料".into(),
        local: "/本地".into(),
        cloud: "/目录".into(),
        upload: true,
        interval_minutes: 15,
        stable_for: 60,
        excludes: vec![],
    });
    for (op, kind, decision, expected) in [
        (
            Operation::Upload,
            PlanKind::File,
            Decision::Skip,
            "无需上传·跳过1项",
        ),
        (
            Operation::Download,
            PlanKind::File,
            Decision::Skip,
            "无需下载·跳过1",
        ),
        (
            sync.clone(),
            PlanKind::Empty,
            Decision::Skip,
            "暂无需要同步的内容",
        ),
        (sync.clone(), PlanKind::Deferred, Decision::Skip, "暂缓1"),
        (sync, PlanKind::File, Decision::Apply, "新增1·预计0B"),
    ] {
        let mut preview = plan(vec![row(item(0), "/目录/文件".into())]);
        preview.metrics[0].kind = kind;
        app.dialogs.push(Dialog::Review {
            draft: Draft {
                op,
                sources: vec![item(0)],
                target: "/目录".into(),
            },
            plan: preview,
            conflict_task: None,
            decisions: vec![decision],
            summary: None,
            loading: None,
            cursor: Default::default(),
            button: 0,
        });
        let text = cells(&render(&mut app, 80, 24));
        assert!(text.contains(expected), "{text}");
        for label in [
            "上传0项",
            "下载0项",
            "新增0",
            "替换0",
            "跳过0",
            "暂缓0",
            "冲突0",
        ] {
            assert!(!text.contains(label), "{text}");
        }
        assert_eq!(
            text.contains("预计0B"),
            expected.contains("预计0B"),
            "{text}"
        );
        app.dialogs.pop();
    }
}
