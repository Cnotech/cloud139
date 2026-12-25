use super::super::app::{App, Content, Dialog, Field};
use super::{
    FG, GRAY, Hit, STRONG, Screen, actions::Action, details::HELP, files::wrapped, review, safe,
};
use crate::protocol::Operation;
use ratatui::layout::Rect;

fn bounds(dialog: &Dialog) -> (u16, u16, &str) {
    match dialog {
        Dialog::Files(menu) => {
            let groups = menu.directory_start > 0 && menu.directory_start < menu.actions.len();
            (
                54,
                8 + u16::from(groups) * 3 + 2 * menu.actions.len() as u16,
                menu.title,
            )
        }
        Dialog::Text {
            title,
            content,
            buttons,
            danger,
            ..
        } => match content {
            Content::Help => (60, 7 + HELP.len() as u16, title),
            Content::File { trash: false, .. } => (62, 15, title),
            Content::Task(_) if buttons.len() > 4 => (74, 19, title),
            Content::File { trash: true, .. } | Content::Task(_) | Content::Rule(_) => {
                (62, 19, title)
            }
            Content::Message(lines) if *danger || title == "离开交互模式" => {
                let rows = lines
                    .iter()
                    .flat_map(|s| s.lines())
                    .map(|s| wrapped(&safe(s), 46).len())
                    .sum::<usize>();
                let base = if *danger { 9 } else { 8 };
                (52, base + rows.clamp(1, 13) as u16, "请确认")
            }
            Content::Message(_) if title == "记录" => (74, 22, title),
            Content::Message(_) if title == "传输批次" => (74, 12, title),
            Content::Message(_) => (62, 12, title),
        },
        Dialog::Input { field, title, .. } => match field {
            Field::PickerPath => (74, 13, "手动输入路径"),
            Field::Path | Field::Download(_) => (74, 11, title),
            Field::UploadPath | Field::RuleExcludes(_) => (74, 15, title),
            Field::Parallel => (58, 11, "并行任务数"),
            Field::Search { .. } => (58, 11, "搜索文件"),
            Field::Name(draft) if draft.op == Operation::Rename => (62, 14, "重命名"),
            Field::Name(_) => (62, 14, "新建文件夹"),
            _ => (58, 11, title),
        },
        Dialog::Checking(check) => super::check::bounds(check),
        Dialog::Picker(picker) if picker.chosen.is_some() => (74, 18, "已选来源"),
        Dialog::Picker(picker) => (74, if picker.is_source() { 26 } else { 24 }, picker.title),
        Dialog::Review {
            draft,
            plan,
            conflict_task,
            ..
        } => review::bounds(draft, plan, conflict_task.is_some()),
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
        let (w, h, title) = bounds(dialog);
        let width = w.min(area.width - 4);
        let height = h.min(
            area.height
                - if matches!(
                    dialog,
                    Dialog::Files(_)
                        | Dialog::Text {
                            content: Content::Help,
                            ..
                        }
                ) {
                    1
                } else {
                    2
                },
        );
        let rect = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        self.modal(rect, title, false);
        let interior = Rect::new(rect.x + 3, rect.y + 2, width - 6, height - 4);
        self.hit(interior, Hit::Body);
        let mut error_y = interior.bottom() - 2;
        match dialog {
            Dialog::Files(menu) => self.file_menu(rect, menu),
            Dialog::Checking(check) => self.checking(interior, check),
            Dialog::Text {
                title,
                content,
                scroll,
                buttons,
                button,
                danger,
            } => {
                let actions: Vec<_> = buttons
                    .iter()
                    .enumerate()
                    .map(|(i, (label, choice))| {
                        let (_, key) = choice.shortcut();
                        let destructive = (*danger && i != 0)
                            || matches!(
                                *label,
                                "永久删除"
                                    | "删除规则"
                                    | "取消任务"
                                    | "移除任务"
                                    | "取消批次"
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
                if let Content::Message(lines) = content {
                    let confirm = *danger || title == "离开交互模式";
                    if confirm {
                        self.text(body, &format!("{title}？"), STRONG);
                        let offset = if *danger { 2 } else { 1 };
                        body.y += offset;
                        body.height = body.height.saturating_sub(offset);
                    }
                    self.message(body, lines, scroll, confirm);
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
                    self.detail(body, content, speed, app.local);
                    if content.has_record() {
                        self.button(
                            Rect::new(area.right() - 9, area.bottom() - 1, 7, 1),
                            "i 记录",
                            Hit::Key(crossterm::event::KeyCode::Char('i')),
                            false,
                        );
                    }
                }
            }
            Dialog::Input { .. } => {
                let base = match stack.last() {
                    Some(Dialog::Picker(picker)) => picker.listing.path.as_str(),
                    _ => "",
                };
                self.form(interior, dialog, &app.message, base);
            }
            Dialog::Picker(picker) => self.picker(interior, picker, &app.message, app.local),
            Dialog::Review { .. } => self.review(interior, dialog),
        }
        if self.submitting {
            self.hits.clear();
        } else if let Some(error) = &app.dialog_error {
            let mut line = Rect::new(interior.x, error_y, interior.width, 1);
            if matches!(dialog, Dialog::Review { .. }) {
                line.width -= 14;
                self.button(
                    Rect::new(line.right() + 1, line.y, 13, 1),
                    "r 重新检查",
                    Hit::Key(crossterm::event::KeyCode::Char('r')),
                    false,
                );
            }
            self.text(line, error, super::RED);
        }
    }

    fn message(&mut self, body: Rect, lines: &[String], scroll: &mut usize, confirm: bool) {
        let text: Vec<_> = lines.iter().flat_map(|s| s.lines()).map(safe).collect();
        let lines: Vec<_> = text.iter().flat_map(|s| wrapped(s, body.width)).collect();
        let more = lines.len() > body.height as usize;
        let capacity = body.height.saturating_sub(u16::from(more)) as usize;
        *scroll = (*scroll).min(lines.len().saturating_sub(capacity));
        for (i, line) in lines.iter().skip(*scroll).take(capacity).enumerate() {
            self.text(
                Rect::new(body.x, body.y + i as u16, body.width, 1),
                line,
                if confirm { GRAY } else { FG },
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
    }
}
