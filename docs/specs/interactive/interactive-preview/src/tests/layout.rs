use super::*;
use crate::app::PAGES;
use ratatui::buffer::Buffer;

fn render(app: &mut App, w: u16, h: u16) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|frame| ui::draw(frame, app)).unwrap();
    term.backend().buffer().clone()
}

fn lines(buffer: &Buffer) -> Vec<String> {
    use unicode_width::UnicodeWidthStr;
    buffer
        .content()
        .chunks(buffer.area.width.into())
        .map(|row| {
            // 中文和表情占两列，第二列是终端保留的空白单元格。
            let mut result = String::new();
            let mut x = 0;
            while x < row.len() {
                let symbol = row[x].symbol();
                result.push_str(symbol);
                x += symbol.width().max(1);
            }
            result
        })
        .collect()
}

#[test]
fn storage_fits_one_row_and_is_distinct_from_transfer_progress() {
    for (w, h) in [(100, 24), (145, 49)] {
        let mut app = App::new();
        let rows = lines(&render(&mut app, w, h));
        assert!(rows[usize::from(h - 6)].starts_with(" │                   │"));
        assert!(rows[usize::from(h - 5)].starts_with(" │ ━━━──── 38/100 GB │"));
        assert!(!rows.join("\n").contains("云空间"));
        let narrow = lines(&render(&mut app, 80, h)).join("\n");
        assert!(!narrow.contains("38/100 GB"));
    }
}

#[test]
fn grouped_progress_uses_the_designs_character_cells() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut app = App::new();
        app.open(1);
        let rows = lines(&render(&mut app, w, h));
        let text = rows.join("\n");
        assert!(!text.contains(['█', '░', '▓']));
        let headers = ["进行中  2", "已暂停  1", "已完成  2"].map(|s| text.find(s).unwrap());
        assert!(headers[0] < headers[1] && headers[1] < headers[2]);
        assert!(text.contains("会议记录.txt"));
        for (percent, amount) in [
            (38, "102 / 268 MB"),
            (64, "768 / 1200 MB"),
            (21, "84 / 400 MB"),
        ] {
            let row = rows.iter().find(|r| r.contains(amount)).unwrap();
            let meter = row.split_once('[').unwrap().1.split_once(']').unwrap().0;
            let fill = (meter.len() * percent + 50) / 100;
            assert_eq!(
                meter,
                format!(
                    "{}>{}",
                    "=".repeat(fill - 1),
                    "-".repeat(meter.len() - fill)
                )
            );
            assert!(row.contains(&format!("{percent}%")));
        }
    }
}

#[test]
fn navigation_icons_keep_labels_aligned_and_settings_has_no_subtitle() {
    let mut app = App::new();
    app.open(4);
    for emoji in [true, false] {
        app.emoji = emoji;
        let buffer = render(&mut app, 100, 24);
        let rows = lines(&buffer);
        assert!(rows[1].contains(" 设置 ─"));
        for (row, icon, initial) in [(5, "↑↓", "传"), (9, "🗑️", "回"), (11, "⚙️", "设")]
        {
            assert_eq!(rows[row].contains(icon), emoji);
            let x = if emoji { 6 } else { 3 };
            assert_eq!(buffer[(x, row as u16)].symbol(), initial);
        }
    }
}

#[test]
fn pages_and_centered_dialogs_fit_the_supported_grids() {
    for (w, h) in [(80, 24), (100, 30), (120, 36)] {
        let mut app = App::new();
        app.plain = false;
        for (page, (title, detail)) in [
            ("名称", "下载到本地"),
            ("进行中", "预计剩余"),
            ("同步规则", "保留两份"),
            ("删除时间", "剩余时间"),
            ("并行任务数", "上传、下载和同步合计，按文件计数（1–16）"),
        ]
        .iter()
        .enumerate()
        {
            app.open(page);
            let main = lines(&render(&mut app, w, h)).join("\n");
            assert!(main.contains(title), "{}", PAGES[page]);
            press(&mut app, Enter);
            let buffer = render(&mut app, w, h);
            let dialog = lines(&buffer).join("\n");
            assert!(dialog.contains(detail), "{}", PAGES[page]);
            let (x, y) = (1..h - 1)
                .find_map(|y| {
                    (2..w / 2)
                        .find(|&x| {
                            buffer[(x, y)].symbol() == "╭"
                                && buffer[(x, y)].bg == ratatui::style::Color::Rgb(32, 32, 32)
                        })
                        .map(|x| (x, y))
                })
                .unwrap_or_else(|| panic!("{w}×{h} {} 弹窗缺少左上角", PAGES[page]));
            assert_eq!(buffer[(w - x - 1, y)].symbol(), "╮");
            for col in x + 1..w - x - 1 {
                let cell = &buffer[(col, y)];
                if cell.symbol() == "─" {
                    assert_eq!(cell.fg, buffer[(x, y)].fg);
                }
            }
            assert!(
                [h - y - 1, h - y - 2]
                    .into_iter()
                    .any(|row| buffer[(x, row)].symbol() == "╰")
            );
            assert!(!app.hits.iter().any(|(_, t)| matches!(t, Target::Row(_))));
            press(&mut app, Esc);
        }
    }
}

#[test]
fn keyboard_and_pointer_keep_the_task_in_focus_after_regrouping() {
    let mut app = App::new();
    app.open(1);
    draw(&mut app, 100);
    click(&mut app, |t| matches!(t, Target::Pause(0)));
    assert_eq!(app.current_job(), Some(0));
    assert!(app.jobs[0].paused);
    press(&mut app, Enter);
    let modal = lines(&render(&mut app, 100, 30)).join("\n");
    assert!(modal.contains("继续任务") && modal.contains("品牌视觉规范.zip"));
    press(&mut app, Enter);
    assert!(app.modal.is_none() && app.jobs[0].paused);
    press(&mut app, Enter);
    press(&mut app, Char('p'));
    assert_eq!(app.cursor, 0);
    assert!(app.jobs[0].active());
    press(&mut app, Char('p'));
    assert!(!app.jobs.iter().any(|j| j.active()));
    press(&mut app, Char('p'));
    assert_eq!(app.jobs.iter().filter(|j| j.active()).count(), 3);
}

#[test]
fn overwrite_requires_explicit_selection() {
    let mut app = App::new();
    app.open(2);
    press(&mut app, Enter);
    press(&mut app, Down);
    assert_eq!(app.modal.as_ref().unwrap().choice, 0);
    press(&mut app, Enter);
    assert!(app.conflict);
    press(&mut app, Enter);
    press(&mut app, Enter);
    assert!(!app.conflict);
    press(&mut app, Enter);
    assert!(
        lines(&render(&mut app, 80, 24))
            .join("\n")
            .contains("运行间隔")
    );
}

#[test]
fn parent_uses_the_checkbox_column_without_a_checkbox() {
    for (w, h) in [(80, 24), (100, 30), (144, 49)] {
        let mut app = App::new();
        press(&mut app, Home);
        for icons in [true, false] {
            app.emoji = icons;
            let buffer = render(&mut app, w, h);
            let parent = app
                .hits
                .iter()
                .find(|(_, t)| matches!(t, Target::Row(0)))
                .unwrap()
                .0;
            let check = app
                .hits
                .iter()
                .find(|(_, t)| matches!(t, Target::Check(1)))
                .unwrap()
                .0;
            let x = check.x;
            let y = parent.y;
            assert_eq!(buffer[(x, check.y)].symbol(), "[");
            if icons {
                assert_eq!(buffer[(x, y)].symbol(), ".");
                assert_eq!(buffer[(x + 1, y)].symbol(), ".");
                for gap in 2..=3 {
                    assert_eq!(buffer[(x + gap, y)].symbol(), " ");
                }
            }
            assert_eq!(buffer[(if icons { x + 4 } else { x }, y)].symbol(), "上");
            assert!(!app.hits.iter().any(|(_, t)| matches!(t, Target::Check(0))));
        }
    }
}
fn click_action(app: &mut App, name: &str) {
    let index = app
        .modal
        .as_ref()
        .unwrap()
        .buttons
        .iter()
        .position(|&b| b == name)
        .unwrap();
    click(app, |t| matches!(t, Target::Button(i) if i == index));
}

fn picker(app: &App) -> &crate::upload::Upload {
    app.modal.as_ref().unwrap().upload.as_deref().unwrap()
}

#[test]
fn upload_navigates_local_directories_and_preserves_both_selections() {
    let mut app = App::new();
    let cloud = app.drive.selected.clone();
    let before = app.jobs.len();
    press(&mut app, Char('u'));
    assert!(picker(&app).selected.is_empty());
    press(&mut app, Up);
    press(&mut app, Char(' '));
    assert!(picker(&app).selected.is_empty());
    press(&mut app, Enter);
    assert_eq!(picker(&app).local.view.dir, "/Users/demo");
    assert_eq!(picker(&app).local.current().unwrap().name(), "Desktop");
    for key in [Enter, Enter, Right, Char(' '), Backspace, Left] {
        press(&mut app, key);
    }
    assert_eq!(picker(&app).local.current().unwrap().name(), "拍摄素材");
    assert_eq!(picker(&app).selected[0].name(), "封面.jpg");
    press(&mut app, Char(' '));
    assert!(!app.modal.as_ref().unwrap().error.is_empty());
    press(&mut app, Down);
    press(&mut app, Char(' '));
    assert_eq!(picker(&app).selected.len(), 2);
    press(&mut app, Esc);
    assert_eq!(app.drive.selected, cloud);
    assert_eq!(app.drive.view.dir, "/项目");
    assert_eq!(app.jobs.len(), before);
}

#[test]
fn conflicts_only_appear_in_review_and_never_overwrite() {
    for (w, h) in [(80, 24), (100, 30), (144, 49)] {
        let mut app = App::new();
        let before = app.jobs.len();
        for key in [Char('u'), End, Char(' '), Up, Char(' ')] {
            press(&mut app, key);
        }
        let screen = lines(&render(&mut app, w, h)).join("\n");
        assert!(
            screen.contains("上一级")
                && screen.contains("预算表.xlsx")
                && screen.contains("已选 2 项")
        );
        assert!(!screen.contains("同名"));
        press(&mut app, Tab);
        press(&mut app, Enter);
        let screen = lines(&render(&mut app, w, h)).join("\n");
        assert!(screen.contains("同名，跳过") && screen.contains("将上传 1 项"));
        let m = app.modal.as_ref().unwrap();
        assert_eq!(m.buttons[m.choice], "取消");
        press(&mut app, Backspace);
        assert_eq!(picker(&app).selected.len(), 2);
        press(&mut app, Char('u'));
        press(&mut app, Char(' '));
        let screen = lines(&render(&mut app, w, h)).join("\n");
        assert!(screen.contains("保留为 预算表 (1).xlsx") && screen.contains("将上传 2 项"));
        assert_eq!(app.jobs.len(), before);
        press(&mut app, Right);
        press(&mut app, Enter);
        assert_eq!(app.jobs.len(), before + 2);
        assert_eq!(app.jobs[before].name, "预算表 (1).xlsx");
        assert_eq!(app.jobs[before].dest, "/项目");
    }
}

#[test]
fn upload_mouse_distinguishes_opening_from_checking_and_skips_duplicates() {
    let mut app = App::new();
    let before = app.jobs.len();
    press(&mut app, Char('u'));
    draw(&mut app, 100);
    click(&mut app, |t| matches!(t, Target::UploadCheck(3)));
    draw(&mut app, 100);
    click(&mut app, |t| matches!(t, Target::UploadRow(2)));
    assert!(picker(&app).local.view.dir.ends_with("交付包"));
    draw(&mut app, 100);
    click(&mut app, |t| matches!(t, Target::UploadCheck(1)));
    draw(&mut app, 100);
    click_action(&mut app, "下一步");
    assert!(picker(&app).review[1].skip);
    draw(&mut app, 100);
    click_action(&mut app, "上传");
    assert_eq!(app.jobs.len(), before + 1);
    assert_eq!(app.jobs.last().unwrap().size, "2.1 MB");
}

#[test]
fn picker_root_empty_folder_and_empty_selection_are_safe() {
    let mut app = App::new();
    for key in [Char('u'), Left, End, Enter] {
        press(&mut app, key);
    }
    assert!(
        lines(&render(&mut app, 80, 24))
            .join("\n")
            .contains("此目录为空")
    );
    for key in [Enter, Left, Left, Left] {
        press(&mut app, key);
    }
    assert_eq!(picker(&app).local.view.display_dir(), "/");
    assert!(!matches!(picker(&app).local.row(0), Some(Row::Parent)));
    press(&mut app, Char('u'));
    assert!(!app.modal.as_ref().unwrap().error.is_empty());
    assert!(!picker(&app).reviewing());
}

#[test]
fn temporarily_collapsing_the_sidebar_keeps_navigation_focus() {
    let mut app = App::new();
    press(&mut app, Left);
    press(&mut app, Down);
    draw(&mut app, 80);
    draw(&mut app, 120);
    press(&mut app, Down);
    assert!(app.zone == Zone::Nav && app.page == 2);
    press(&mut app, Right);
    assert!(app.zone == Zone::Main && app.page == 2);
}

#[test]
fn sidebar_updates_the_panel_before_focus_moves_to_it() {
    let mut app = App::new();
    let selection = app.drive.selected.clone();
    let file = app.drive.view.focus;
    press(&mut app, Left);
    for (key, text) in [
        (Down, "进行中"),
        (Down, "同步规则"),
        (End, "并行任务数"),
        (Up, "删除时间"),
        (Home, "名称"),
    ] {
        press(&mut app, key);
        let panel = lines(&render(&mut app, 100, 30)).join("\n");
        assert!(panel.contains(text), "{text}");
        assert!(app.zone == Zone::Nav && app.modal.is_none());
    }
    assert_eq!(app.drive.view.focus, file);
    assert_eq!(app.drive.selected, selection);
    app.mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 4,
        row: 3,
        modifiers: KeyModifiers::NONE,
    });
    assert!(app.zone == Zone::Nav && app.page == 1);
    press(&mut app, Enter);
    assert!(app.zone == Zone::Main && app.modal.is_none());
    press(&mut app, Down);
    assert_eq!((app.page, app.cursor), (1, 1));
}

#[test]
fn connected_dot_is_green_and_address_stays_gray() {
    use ratatui::style::Color;
    let mut app = App::new();
    app.endpoint = "127.0.0.1:13980".parse().unwrap();
    app.plain = false;
    let buffer = render(&mut app, 80, 24);
    assert_eq!(buffer[(2, 22)].symbol(), "●");
    assert_eq!(buffer[(2, 22)].fg, Color::Rgb(98, 205, 138));
    assert_eq!(buffer[(4, 22)].fg, Color::Rgb(162, 162, 162));
    app.plain = true;
    let buffer = render(&mut app, 80, 24);
    assert_eq!(buffer[(2, 22)].symbol(), "●");
    assert_eq!(buffer[(2, 22)].fg, Color::Reset);
}

#[test]
fn endpoint_is_only_shown_in_the_lower_left_and_fits_with_status_actions() {
    for (w, h) in [(80, 24), (100, 30), (144, 49)] {
        let mut app = App::new();
        for address in [
            "127.0.0.1:13980",
            "192.0.2.10:49152",
            "[2001:db8:1234:5678:abcd:ef01:2345:6789]:65535",
        ] {
            app.endpoint = address.parse().unwrap();
            for page in 0..PAGES.len() {
                app.open(page);
                let rows = lines(&render(&mut app, w, h));
                let footer = rows[rows.len() - 2..].join("\n");
                assert!(
                    footer
                        .lines()
                        .any(|line| line.starts_with(&format!("  ● {address}")))
                );
                assert_eq!(rows.join("\n").matches(address).count(), 1);
                for label in ["↑ 上传 1", "↓ 下载 1", "! 同步冲突 1", "? 帮助", "q 离开"]
                {
                    assert!(footer.contains(label), "{footer}");
                }
                if w < 100 {
                    assert!(footer.contains("m 菜单"));
                }
            }
            app.open(0);
            for key in ['u', 'd', '!'] {
                press(&mut app, Char(key));
                let rows = lines(&render(&mut app, w, h));
                assert!(
                    rows[rows.len() - 2..]
                        .iter()
                        .any(|line| line.starts_with(&format!("  ● {address}")))
                );
                assert_eq!(rows.join("\n").matches(address).count(), 1);
                press(&mut app, Esc);
            }
        }
    }
}

#[test]
fn transfer_footer_only_shows_the_configured_limit_even_when_empty() {
    let mut app = App::new();
    app.open(4);
    press(&mut app, Enter);
    assert_eq!(app.modal.as_ref().unwrap().title, "并行任务数");
    press(&mut app, Backspace);
    app.paste("15");
    press(&mut app, Enter);
    assert_eq!(app.limit, 15);
    press(&mut app, Char('+'));
    app.open(1);
    for (w, h) in [(145, 49), (80, 24)] {
        let panel = lines(&render(&mut app, w, h));
        let footer = panel
            .iter()
            .position(|s| s.contains("并行任务数 16"))
            .unwrap();
        assert!(!panel.iter().any(|s| s.contains("查看详情")));
        assert!(!app.hits.iter().any(|(rect, target)| {
            matches!(target, Target::Row(_))
                && rect.y <= footer as u16
                && rect.bottom() > footer as u16
        }));
        app.jobs.clear();
    }
}

#[test]
fn transfer_tools_support_focus_shortcuts_and_safe_clearing() {
    for (w, h) in [(80, 24), (145, 49)] {
        let mut app = App::new();
        app.open(1);
        let panel = lines(&render(&mut app, w, h));
        assert!(panel[1].contains("c 清除已完成"));
        assert!(!panel.join("\n").contains("清除记录"));
        let before = app.jobs.len();
        press(&mut app, End);
        press(&mut app, Tab);
        assert!(app.zone == Zone::Tools && app.toolbar == 0);
        press(&mut app, Right);
        assert_eq!(app.tools()[app.toolbar].1, Char('c'));
        press(&mut app, Enter);
        let m = app.modal.as_ref().unwrap();
        assert_eq!(m.title, "清除已完成记录");
        assert_eq!(m.buttons[m.choice], "取消");
        assert!(m.lines[0].contains("2 条记录"));
        press(&mut app, Enter);
        assert!(app.modal.is_none() && app.zone == Zone::Main);
        assert_eq!(app.jobs.len(), before);
        assert_eq!(app.cursor, before - 1);

        press(&mut app, Char('c'));
        press(&mut app, F(9));
        assert_eq!(app.jobs.len(), before - 2);
        assert!(app.jobs.iter().all(|j| j.progress < 1000));
        assert!(app.current_job().is_some());
        assert!(!lines(&render(&mut app, w, h))[1].contains("清除已完成"));
        press(&mut app, Char('c'));
        assert!(app.modal.is_none());
    }
}

#[test]
fn completed_only_toolbar_disappears_when_the_last_record_is_cleared() {
    let mut app = App::new();
    app.open(1);
    app.jobs.retain(|job| job.progress == 1000);
    draw(&mut app, 100);
    press(&mut app, Tab);
    assert_eq!(app.tools()[app.toolbar].1, Char('c'));
    press(&mut app, Esc);
    click(&mut app, |t| matches!(t, Target::Key(Char('c'))));
    press(&mut app, F(9));
    assert!(app.jobs.is_empty() && app.tools().is_empty());
    press(&mut app, Tab);
    assert!(app.zone == Zone::Nav);
}

#[test]
fn close_is_first_and_aligned_with_the_left_edge_of_the_action_bar() {
    for (w, h) in [(80, 24), (145, 49)] {
        for (page, keys) in [
            (0, vec![Enter, Char('i')]),
            (1, vec![Enter]),
            (1, vec![End, Enter]),
            (2, vec![Down, Enter]),
            (3, vec![Enter]),
            (0, vec![Char('?')]),
        ] {
            let mut app = App::new();
            app.open(page);
            for key in keys {
                press(&mut app, key);
            }
            let buffer = render(&mut app, w, h);
            let modal = app.modal.as_ref().unwrap();
            assert_eq!(modal.buttons[0], "关闭");
            assert_eq!(modal.choice, 0);
            let mut buttons = app
                .hits
                .iter()
                .filter_map(|(rect, target)| match target {
                    Target::Button(i) => Some((*i, *rect)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            buttons.sort_by_key(|(i, _)| *i);
            let close = buttons[0].1;
            assert_eq!(buffer[(close.x, close.y - 2)].symbol(), "─");
            assert_ne!(buffer[(close.x - 1, close.y - 2)].symbol(), "─");
            assert!(
                buttons
                    .windows(2)
                    .all(|pair| pair[0].1.right() < pair[1].1.x)
            );
            if buttons.len() > 1 {
                press(&mut app, Tab);
                assert_eq!(app.modal.as_ref().unwrap().choice, 1);
                press(&mut app, Left);
            }
            click(&mut app, |t| matches!(t, Target::Button(0)));
            assert!(app.modal.is_none());
        }
    }
}

#[test]
fn transfer_actions_are_local_and_details_default_to_close() {
    let mut app = App::new();
    app.open(1);
    let panel = lines(&render(&mut app, 80, 24));
    assert!(!panel[1].contains("上传") && panel[1].contains("p 全部暂停"));
    press(&mut app, Char('u'));
    assert!(app.modal.is_none());
    for cursor in [0, 2, 3] {
        app.cursor = cursor;
        let states: Vec<_> = app.jobs.iter().map(|j| j.paused).collect();
        press(&mut app, Enter);
        let m = app.modal.as_ref().unwrap();
        assert_eq!(m.buttons[m.choice], "关闭");
        assert_eq!(m.buttons.iter().filter(|&&b| b == "关闭").count(), 1);
        let dialog = lines(&render(&mut app, 80, 24)).join("\n");
        assert!(dialog.contains("Esc 关闭") && dialog.contains("Del 移除任务"));
        assert_eq!(dialog.contains("p 暂停任务"), cursor == 0);
        assert_eq!(dialog.contains("p 继续任务"), cursor == 2);
        press(&mut app, Enter);
        assert!(app.modal.is_none());
        assert_eq!(
            states,
            app.jobs.iter().map(|j| j.paused).collect::<Vec<_>>()
        );
    }
    app.cursor = 0;
    press(&mut app, Enter);
    press(&mut app, Char('p'));
    assert!(app.jobs[0].paused && app.jobs[1].active());
    press(&mut app, Enter);
    press(&mut app, Delete);
    assert_eq!(app.modal.as_ref().unwrap().title, "移除任务");
    press(&mut app, Delete);
    press(&mut app, Enter);
    assert_eq!(app.jobs.len(), 5);
    press(&mut app, Enter);
    press(&mut app, Delete);
    press(&mut app, F(9));
    assert_eq!(app.jobs.len(), 4);
    assert!(app.jobs.iter().all(|j| j.name != "品牌视觉规范.zip"));
}

#[test]
fn form_shortcuts_do_not_intercept_text_or_pasted_keys() {
    let mut app = App::new();
    press(&mut app, Char('/'));
    for ch in "pducimn123".chars() {
        press(&mut app, Char(ch));
    }
    app.paste("F9");
    let dialog = lines(&render(&mut app, 80, 24)).join("\n");
    assert!(dialog.contains("pducimn123F9") && dialog.contains("F9 搜索"));
    press(&mut app, Tab);
    press(&mut app, F(9));
    assert!(app.modal.is_none());
    assert_eq!(app.drive.view.query, "pducimn123F9");
}

#[test]
fn detail_shortcuts_do_not_leak_to_the_underlying_page() {
    let mut app = App::new();
    press(&mut app, Enter);
    press(&mut app, Char('i'));
    press(&mut app, Char('d'));
    assert_eq!(app.modal.as_ref().unwrap().title, "↓ 下载到本地");
    press(&mut app, Esc);
    app.open(2);
    press(&mut app, Down);
    press(&mut app, Enter);
    press(&mut app, Enter);
    assert!(app.rules[0].enabled);
    press(&mut app, Enter);
    press(&mut app, Char('p'));
    assert!(!app.rules[0].enabled);
    press(&mut app, Char('!'));
    press(&mut app, Char('2'));
    assert_eq!(app.resolution, 1);
    press(&mut app, Enter);
    assert!(app.conflict);
}

#[test]
fn destination_controls_fit_the_supported_grids() {
    for (w, h) in [(80, 24), (100, 30), (144, 49)] {
        for (keys, labels) in [
            (
                vec![Enter, Char('c')],
                ["云端目录", "e 手动输入路径", "F9 确认复制"],
            ),
            (
                vec![Enter, Char('m')],
                ["云端目录", "e 手动输入路径", "F9 确认移动"],
            ),
            (
                vec![Char('d')],
                ["服务端本机", "e 手动输入路径", "F9 开始下载"],
            ),
            (
                vec![Char('u')],
                ["e 手动输入路径", "t 更改目标", "u 下一步"],
            ),
            (
                vec![Char('u'), Char('t')],
                ["云端目录", "e 手动输入路径", "F9 选用此目录"],
            ),
            (
                vec![Char('u'), End, Char(' '), Char('u')],
                ["退格 返回选择", "t 更改目标", "F9 上传 0 项"],
            ),
        ] {
            let mut app = App::new();
            for key in keys {
                press(&mut app, key);
            }
            let screen = lines(&render(&mut app, w, h)).join("\n");
            for label in labels {
                assert!(screen.contains(label), "{label}\n{screen}");
            }
        }
    }
}

#[test]
fn trash_actions_and_irreversible_warnings_fit_each_grid() {
    for (w, h) in [(80, 24), (100, 30), (145, 49)] {
        let mut app = App::new();
        app.open(3);
        let list = lines(&render(&mut app, w, h)).join("\n");
        for label in ["r 还原", "Del 永久删除", "c 清空回收站", "Space 勾选"] {
            assert!(list.contains(label), "{label}");
        }
        assert!(!list.contains("只读"));
        press(&mut app, Down);
        press(&mut app, Enter);
        let detail = lines(&render(&mut app, w, h)).join("\n");
        assert!(detail.contains("Esc 关闭") && detail.contains("Del 永久删除"));
        press(&mut app, Delete);
        let confirm = lines(&render(&mut app, w, h)).join("\n");
        assert!(confirm.contains("/项目/临时素材/") && confirm.contains("无法恢复"));
        assert!(confirm.contains("Esc 取消") && confirm.contains("F9 确认删除"));
        press(&mut app, Esc);
        press(&mut app, Esc);
        press(&mut app, Char('c'));
        let confirm = lines(&render(&mut app, w, h)).join("\n");
        assert!(confirm.contains("全部 4 项") && confirm.contains("F9 确认清空"));
    }
}
