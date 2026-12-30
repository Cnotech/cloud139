use super::super::app::{App, Content, Dialog, Field, RuleEditor};
use super::{FG, GRAY, Hit, STRONG, Screen, actions::Action, files::wrapped, review, safe};
use crate::protocol::Operation;
use ratatui::layout::Rect;

fn bounds(dialog: &Dialog, row_gap: u16) -> (u16, u16, &str) {
    let list_height = |count: usize| {
        let count = count as u16;
        count + count.saturating_sub(1) * row_gap
    };
    match dialog {
        Dialog::Advanced(editor) => {
            // 用最长的固定选项列表计算高度，切换菜单时保持弹窗位置不变。
            let height = 14 + list_height(RuleEditor::STABILITY.len() + 1) - row_gap;
            let title = if editor.editing.is_some() {
                "编辑同步规则"
            } else {
                "新建同步规则 · 高级"
            };
            (76, height, title)
        }
        Dialog::Login(login) => (
            62,
            11,
            if login.initial {
                "登录"
            } else {
                "重新登录"
            },
        ),
        Dialog::Background(view) => (
            74,
            21,
            if view.detail.is_some() {
                "后台操作详情"
            } else {
                "后台操作"
            },
        ),
        Dialog::TaskMenu { actions, .. } => (44, 8 + list_height(actions.len()), "更多操作"),
        Dialog::Sort(_) => (
            44,
            8 + list_height(super::super::app::SORTS.len()),
            "排序方式",
        ),
        Dialog::Files(menu) => {
            let items = list_height(menu.directory_start);
            let directory = list_height(menu.actions.len() - menu.directory_start);
            // 两组之间单独留出分隔线、目录标题和空行。
            let separator = if items > 0 && directory > 0 { 3 } else { 0 };
            (54, 10 + items + separator + directory, menu.title)
        }
        Dialog::Text {
            title,
            content,
            buttons,
            danger,
            ..
        } => match content {
            Content::Version => (50, 13, title),
            Content::Help(rows) => (60, 7 + list_height(rows.len()), title),
            Content::File { .. } => (62, 15, title),
            Content::Task(task) => (
                62,
                19 + 2 * u16::from(task.rule.is_some()) + u16::from(buttons.len() >= 5),
                title,
            ),
            Content::Rule(_) | Content::Log(_) => (76, 22, title),
            Content::Exit(prompt) => (68, prompt.height(row_gap), title),
            Content::Message(lines) if *danger => {
                let rows = lines
                    .iter()
                    .flat_map(|s| s.lines())
                    .map(|s| wrapped(&safe(s), 46).len())
                    .sum::<usize>();
                (62, 9 + rows.clamp(1, 13) as u16, title)
            }

            Content::Message(_) => (62, 12, title),
        },
        Dialog::Input { field, title, .. } => match field {
            Field::PickerPath => (74, 13, "输入路径"),
            Field::Path => (62, 14, title),
            Field::UploadPath => (74, 15, title),
            Field::Parallel => (58, 11, "并行任务数"),
            Field::Search { .. } => (58, 11, "搜索文件"),
            Field::Name(draft) if draft.op == Operation::Rename => (62, 14, "重命名"),
            Field::Name(_) => (62, 14, "新建文件夹"),
            _ => (58, 11, title),
        },
        Dialog::Checking(check) => super::check::bounds(check, row_gap),
        Dialog::Picker(picker) if picker.chosen.is_some() => (74, 18, "已选来源"),
        Dialog::Picker(picker) => (74, if picker.is_source() { 26 } else { 24 }, picker.title),
        Dialog::Review {
            draft,
            plan,
            conflict_task,
            ..
        } => review::bounds(draft, plan, conflict_task.is_some(), row_gap),
    }
}

impl Screen<'_, '_> {
    pub(super) fn popup(&mut self, area: Rect, app: &mut App) {
        let Some((dialog, stack)) = app.dialogs.split_last_mut() else {
            return;
        };
        if app.small {
            return;
        }
        if let Dialog::Login(login) = dialog
            && login.token.is_none()
            && !login.committing
        {
            self.scan_login(area, login);
            return;
        }
        let (w, h, title) = bounds(dialog, self.row_gap);
        let width = w.min(area.width - 4);
        let margin = if matches!(dialog, Dialog::Login(_) | Dialog::Files(_)) {
            0
        } else {
            2
        };
        let height = h.min(area.height - margin);
        let rect = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        self.modal(rect, title, false);
        let interior = Rect::new(rect.x + 3, rect.y + 2, width - 6, height - 4);
        self.hit(interior, Hit::Body);
        // Esc 会弹出当前层，按实际保留的上一步决定按钮文案。
        let escape = if stack.is_empty() {
            "取消"
        } else {
            "上一步"
        };
        let mut error_y = interior.bottom() - 2;
        match dialog {
            Dialog::Advanced(editor) => self.rule_editor(
                interior,
                editor,
                stack.last(),
                app.local,
                app.dialog_error.is_some(),
            ),
            Dialog::Login(login) => self.login(rect, login),
            Dialog::Background(view) => {
                self.activity(interior, view, &app.totals.background, app.local)
            }
            Dialog::TaskMenu { actions, selected } => {
                for (index, (label, choice)) in actions.iter().enumerate() {
                    let y = interior.y + index as u16 * (1 + self.row_gap);
                    self.menu_row(
                        Rect::new(interior.x, y, interior.width, 1),
                        index,
                        *selected,
                        label,
                        choice.shortcut().1,
                        false,
                    );
                }
                self.actions(
                    interior,
                    &[Action::new(
                        "Esc",
                        "上一步",
                        Hit::Key(crossterm::event::KeyCode::Esc),
                    )],
                    (*selected == actions.len()).then_some(0),
                );
            }
            Dialog::Files(menu) => self.file_menu(rect, menu, h.saturating_sub(height)),
            Dialog::Sort(menu) => self.sort_menu(interior, menu, app.order, app.sorting.is_some()),
            Dialog::Checking(check) => self.checking(interior, check, escape),
            Dialog::Text {
                content,
                scroll,
                buttons,
                button,
                danger,
                notice,
                ..
            } => {
                let actions: Vec<_> = buttons
                    .iter()
                    .enumerate()
                    .map(|(i, (label, choice))| {
                        let (code, key) = choice.shortcut();
                        let label = if code == crossterm::event::KeyCode::Esc && !stack.is_empty() {
                            escape
                        } else {
                            *label
                        };
                        let destructive = (*danger && i != 0)
                            || matches!(
                                label,
                                "永久删除"
                                    | "删除"
                                    | "取消任务"
                                    | "移除记录"
                                    | "解除占用"
                                    | "结束跟踪"
                                    | "离开"
                            );
                        Action::new(key, label, Hit::DialogButton(i)).danger(destructive)
                    })
                    .collect();
                let divider = self.actions(interior, &actions, Some(*button));
                error_y = divider + 1;
                let mut body = Rect {
                    height: divider - interior.y,
                    ..interior
                };
                if let Some(notice) = notice
                    && body.height > 1
                    && !self.submitting
                    && app.dialog_error.is_none()
                {
                    body.height -= 1;
                    self.notice(Rect::new(body.x, divider - 1, body.width, 1), notice);
                }
                if let Content::Exit(prompt) = content {
                    self.exit_prompt(body, prompt, scroll);
                } else if let Content::Message(lines) = content {
                    self.message(body, lines, scroll, *danger, *danger);
                } else {
                    let speed = if let Content::Task(task) = content {
                        let current = app
                            .tasks
                            .iter()
                            .find(|t| t.id == task.id && t.revision == task.revision);
                        if let Some(current) = current {
                            task.bytes = current.bytes;
                        }
                        app.rates.speed(task)
                    } else {
                        None
                    };
                    self.detail(
                        body,
                        content,
                        speed,
                        app.local,
                        app.server_version.as_ref(),
                        &app.update,
                    );
                    if let Content::Task(task) = content
                        && let Some(id) = &task.rule
                    {
                        let name = app
                            .rules
                            .iter()
                            .find(|rule| &rule.id == id)
                            .map_or("已删除", |rule| rule.spec.name.as_str());
                        self.info(body, 13, "同步规则", name);
                    }
                }
            }
            Dialog::Input { .. } => {
                let base = match stack.last() {
                    Some(Dialog::Picker(picker)) => picker.listing.path.as_str(),
                    _ => &app.files.path,
                };
                self.form(interior, dialog, &app.message, base, escape);
            }
            Dialog::Picker(picker) => self.picker(interior, picker, &app.message, app.local),
            Dialog::Review { .. } => {
                self.review(interior, dialog, app.dialog_error.is_some(), escape)
            }
        }
        if self.submitting {
            self.hits.clear();
        } else if let Some(error) = &app.dialog_error {
            let line = Rect::new(interior.x, error_y, interior.width, 1);
            self.text(line, error, super::RED);
        }
    }

    pub(super) fn message(
        &mut self,
        body: Rect,
        lines: &[String],
        scroll: &mut usize,
        confirm: bool,
        danger: bool,
    ) -> usize {
        let text: Vec<_> = lines.iter().flat_map(|s| s.lines()).map(safe).collect();
        let lines: Vec<_> = text.iter().flat_map(|s| wrapped(s, body.width)).collect();
        let more = lines.len() > body.height as usize;
        let capacity = body.height.saturating_sub(u16::from(more)) as usize;
        *scroll = (*scroll).min(lines.len().saturating_sub(capacity));
        for (i, line) in lines.iter().skip(*scroll).take(capacity).enumerate() {
            self.text(
                Rect::new(body.x, body.y + i as u16, body.width, 1),
                line,
                if danger && i == 1 {
                    super::RED
                } else if confirm && i == 0 {
                    STRONG
                } else if confirm {
                    GRAY
                } else {
                    FG
                },
            );
        }
        if more && body.height > 0 {
            self.right(
                body.right(),
                body.bottom() - 1,
                &format!("↑↓ 滚动  {} / {}", *scroll + capacity, lines.len()),
                GRAY,
            );
        }
        lines.len().saturating_sub(capacity)
    }
}
