use super::super::app::{App, Dialog, Field, Picker, Row, picker_parent};
use super::{FG, GOLD, GRAY, Hit, RED, Screen, clipped, safe, width};
use crate::protocol::{Decision, Operation, PlanKind};
use crossterm::event::KeyCode;
use ratatui::{
    layout::Rect,
    style::{Color, Style},
    widgets::Clear,
};
use unicode_width::UnicodeWidthStr;

impl Screen<'_, '_> {
    pub(super) fn popup(&mut self, area: Rect, app: &mut App) {
        let Some(dialog) = app.dialogs.last_mut() else {
            return;
        };
        if area.width < 12 || area.height < 5 {
            return;
        }
        let (target_width, target_height, title) = match &*dialog {
            Dialog::Text {
                title,
                lines,
                buttons,
                ..
            } => (
                74,
                8 + lines.len().min(11) as u16 + (buttons.len() > 5) as u16,
                title.as_str(),
            ),
            Dialog::Input { title, .. } => (72, 8, *title),
            Dialog::Picker(picker) => (88, 25, picker.title),
            Dialog::Review { .. } => (94, 26, "确认操作"),
        };
        let width = area.width.saturating_sub(4).min(target_width);
        let height = area.height.saturating_sub(2).min(target_height);
        if width < 8 || height < 5 {
            return;
        }
        let rect = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        self.frame.render_widget(Clear, rect);
        if self.color {
            self.frame
                .buffer_mut()
                .set_style(rect, Style::default().bg(Color::Rgb(32, 32, 32)).fg(FG));
        }
        self.border(rect, title, true);
        let interior = Rect::new(rect.x + 2, rect.y + 1, rect.width - 4, rect.height - 2);
        self.hit(interior, Hit::Body);
        match dialog {
            Dialog::Text {
                lines,
                buttons,
                button,
                danger,
                ..
            } => {
                let labels = buttons.iter().map(|(label, _)| *label).collect::<Vec<_>>();
                let start = self.buttons(interior, &labels, *button);
                let text = lines.join("\n");
                let content = Rect::new(
                    interior.x,
                    interior.y,
                    interior.width,
                    start.saturating_sub(interior.y + 1),
                );
                self.paragraph(content, &text, if *danger { RED } else { FG });
            }
            Dialog::Input {
                title: _,
                value,
                at,
                field,
            } => {
                self.form(interior, value, *at, field, &app.message);
            }
            Dialog::Picker(picker) => self.picker(interior, picker, &app.message),
            Dialog::Review {
                draft,
                plan,
                decisions,
                summary,
                retargetable,
                cursor,
                button,
            } => {
                // 翻页和移动光标不改变决策，避免每帧遍历整个计划。
                let (text, danger) = summary.get_or_insert_with(|| {
                    (
                        preview_summary(plan, decisions, &draft.op),
                        matches!(draft.op, Operation::Remove | Operation::Purge)
                            || decisions.contains(&Decision::Overwrite),
                    )
                });
                let dangerous = *danger;
                let irreversible = draft.op == Operation::Purge;
                self.text(interior, text, if dangerous { RED } else { FG });
                let mut info = if plan.metrics.len() > crate::protocol::PLAN_PAGE {
                    format!(
                        "[ ] 翻页  {}–{} / {} · 确认全部页",
                        plan.offset + 1,
                        plan.offset + plan.rows.len(),
                        plan.metrics.len()
                    )
                } else {
                    String::new()
                };
                if let Some(space) = plan.available {
                    info.push_str(&format!("  可用 {}", super::bytes(space)));
                }
                if let Operation::Sync(rule) = &draft.op
                    && !rule.excludes.is_empty()
                {
                    info.push_str(&format!("  排除 {}", rule.excludes.join("、")));
                }
                self.text(
                    Rect::new(interior.x, interior.y + 2, interior.width, 1),
                    &info,
                    GRAY,
                );
                let mut target = format!("目标：{}", draft.target);
                if let Operation::Sync(rule) = &draft.op {
                    target = format!(
                        "{} → {}  ·  每 {} 分钟",
                        if rule.upload {
                            rule.local.as_str()
                        } else {
                            rule.cloud.as_str()
                        },
                        if rule.upload {
                            rule.cloud.as_str()
                        } else {
                            rule.local.as_str()
                        },
                        rule.interval_minutes
                    );
                }
                if irreversible {
                    target = "永久删除后无法恢复。目录操作包含子项。".into();
                } else if draft.op == Operation::Remove {
                    let directories = draft.sources.iter().filter(|item| item.dir).count();
                    let files = draft.sources.len() - directories;
                    target = if directories > 0 {
                        format!("回收 {directories} 个目录及其子项、{files} 个文件。")
                    } else {
                        format!("回收 {files} 个文件。")
                    };
                } else if draft.op == Operation::Restore {
                    target = "按所选回收站条目还原，实际落点由云端确认。".into();
                }
                self.text(
                    Rect::new(interior.x, interior.y + 1, interior.width, 1),
                    &target,
                    if dangerous { RED } else { GRAY },
                );
                let button_row = self.buttons(interior, &["取消", "确认"], *button);
                let hint_y = button_row.saturating_sub(1);
                let hint = match (&draft.op, retargetable) {
                    (Operation::Upload, true) => {
                        "Space 选择冲突处理  ·  t 更改目标  ·  Backspace 返回来源"
                    }
                    (Operation::Download | Operation::Copy | Operation::Move, true) => {
                        "Space 选择冲突处理  ·  t 更改目标"
                    }
                    _ => "Space 切换处理  ·  ←→ 选择按钮  ·  Enter 执行",
                };
                self.text(Rect::new(interior.x, hint_y, interior.width, 1), hint, GRAY);
                let y = interior.y + 3;
                let available = hint_y.saturating_sub(y);
                let capacity = (available / 2) as usize;
                cursor.fit(plan.rows.len(), capacity);
                for (offset, row) in plan.rows.iter().skip(cursor.top).take(capacity).enumerate() {
                    let index = cursor.top + offset;
                    let area = Rect::new(interior.x, y + offset as u16 * 2, interior.width, 2);
                    self.hit(area, Hit::PlanRow(index));
                    if index == cursor.index {
                        self.highlight(area);
                    }
                    let decision = match &decisions[plan.offset + index] {
                        Decision::Apply => "执行",
                        Decision::Skip => "跳过",
                        Decision::KeepBoth => "保留两份",
                        Decision::Rename(_) => "另存",
                        Decision::Overwrite => "替换",
                    };
                    let detail = format!("[{decision}] {}", row.source.path);
                    self.text(
                        area,
                        &detail,
                        if decisions[plan.offset + index] == Decision::Overwrite {
                            RED
                        } else {
                            FG
                        },
                    );
                    let line = Rect::new(area.x + 2, area.y + 1, area.width.saturating_sub(2), 1);
                    let note = if let Decision::Rename(name) = &decisions[plan.offset + index] {
                        format!("另存为 {name}")
                    } else if row.note.is_empty() {
                        row.target.clone()
                    } else {
                        format!("{} · {}", row.target, row.note)
                    };
                    self.text(line, &note, GRAY);
                }
            }
        }
    }

    fn buttons(&mut self, interior: Rect, labels: &[&str], selected: usize) -> u16 {
        let padded = labels
            .iter()
            .map(|label| format!(" {label} "))
            .collect::<Vec<_>>();
        let mut positions = Vec::with_capacity(labels.len());
        let (mut x, mut row) = (0, 0);
        for label in &padded {
            let columns = width(label).min(interior.width);
            if x + columns > interior.width {
                x = 0;
                row += 1;
            }
            positions.push((x, row, columns));
            x += columns + 1;
        }
        let first = interior.bottom().saturating_sub(row + 1).max(interior.y);
        for (index, (x, row, columns)) in positions.into_iter().enumerate() {
            let y = first + row;
            if y < interior.bottom() {
                self.button(
                    Rect::new(interior.x + x, y, columns, 1),
                    &padded[index],
                    Hit::DialogButton(index),
                    index == selected,
                );
            }
        }
        first
    }

    fn form(&mut self, area: Rect, value: &str, at: usize, field: &Field, message: &str) {
        let value_before = value[..at].rsplit('\n').next().unwrap_or("");
        let value_after = value[at..].split('\n').next().unwrap_or("");
        let mut start = 0;
        let before_width = value_before.width();
        if before_width >= area.width as usize {
            let minimum = before_width - (area.width as usize - 2);
            for (index, _) in value_before.char_indices() {
                if value_before[..index].width() >= minimum {
                    start = index;
                    break;
                }
            }
        }
        let before = safe(&value_before[start..]);
        let cursor_x = area.x + width(&before).min(area.width.saturating_sub(1));
        let y = area.y + 1.min(area.height.saturating_sub(1));
        let printed = format!("{before}{}", safe(value_after));
        let line = Rect::new(area.x, y, area.width, 1);
        self.text(line, &printed, FG);
        self.frame.set_cursor_position((cursor_x, y));
        let hint = match field {
            Field::Search { scoped: true } => "范围：当前目录及子目录 · Tab 切换范围",
            Field::Search { scoped: false } => "范围：全盘 · Tab 切换范围",
            Field::RuleExcludes(_) | Field::UploadPath => "可粘贴多行 · Enter 提交 · Esc 取消",
            _ => "Enter 提交 · Esc 取消",
        };
        if y + 1 < area.bottom() {
            self.text(Rect::new(area.x, y + 1, area.width, 1), hint, GRAY);
        }
        if y + 2 < area.bottom() {
            self.text(Rect::new(area.x, y + 2, area.width, 1), message, GOLD);
        }
    }

    fn picker(&mut self, area: Rect, picker: &mut Picker, message: &str) {
        let source = picker.is_source();
        let path = if picker.listing.path.is_empty() {
            "服务主机默认目录"
        } else {
            &picker.listing.path
        };
        self.text(area, path, FG);
        if source {
            let target = picker.cloud_target.as_deref().unwrap_or("请选择目录");
            self.text(
                Rect::new(area.x, area.y + 1, area.width, 1),
                &format!("云端目标：{target} · 已选 {} 项", picker.selected.len()),
                GRAY,
            );
        }
        let controls_y = area.bottom() - 1;
        let tools = if source {
            vec![
                (KeyCode::Char('e'), "e 路径"),
                (KeyCode::Char('a'), "a 添加来源"),
                (KeyCode::Char('x'), "x 移除末项"),
                (KeyCode::Char('t'), "t 更改目标"),
                (KeyCode::F(9), "F9 下一步"),
            ]
        } else {
            vec![
                (KeyCode::Char('e'), "e 手动输入路径"),
                (KeyCode::F(9), "F9 使用当前目录"),
            ]
        };
        let mut x = area.x;
        for (key, label) in tools {
            let space = area.right().saturating_sub(x);
            if width(label) <= space {
                let used = self.button(
                    Rect::new(x, controls_y, space, 1),
                    label,
                    Hit::Key(key),
                    false,
                );
                x += used + 2;
            }
        }
        let y = area.y + if source { 3 } else { 2 };
        let available = controls_y.saturating_sub(y + 1);
        let parent = picker_parent(picker);
        let count = picker.listing.count(parent);
        let selected_height =
            u16::from(source && !picker.selected.is_empty() && available >= 5) * 2;
        let viewport = available.saturating_sub(selected_height);
        picker.listing.cursor.fit(count, viewport as usize);
        let status = if let Some(error) = &picker.listing.error {
            format!("{error} · Enter 重试")
        } else if picker.listing.pending.is_some() {
            "正在加载…".into()
        } else if count == 0 {
            "没有项目".into()
        } else {
            message.into()
        };
        if controls_y > area.y {
            self.text(
                Rect::new(area.x, controls_y - 1, area.width, 1),
                &status,
                GRAY,
            );
        }
        for (offset, index) in (picker.listing.cursor.top..count)
            .take(viewport as usize)
            .enumerate()
        {
            let line = Rect::new(area.x, y + offset as u16, area.width, 1);
            if picker.listing.cursor.index == index {
                self.highlight(line);
            }
            self.hit(line, Hit::PickerRow(index));
            match picker.listing.row(index, parent) {
                Some(Row::Parent) => self.text(line, "    ⮌ 上一级", GRAY),
                Some(Row::More) => {
                    let label = if picker.listing.pending.is_some() {
                        "正在加载…"
                    } else {
                        "加载更多"
                    };
                    self.text(line, label, GOLD);
                }
                Some(Row::Entry(item)) => {
                    let inset = if source { 4 } else { 0 };
                    if source {
                        let checked = picker
                            .selected
                            .iter()
                            .any(|selected| selected.path == item.path);
                        let mark = if checked { "[×]" } else { "[ ]" };
                        let check = Rect::new(line.x, line.y, 3, 1);
                        self.text(check, mark, if checked { GOLD } else { GRAY });
                        self.hit(check, Hit::PickerCheck(index));
                    }
                    let suffix = if item.dir { "/" } else { "" };
                    self.text(
                        Rect::new(line.x + inset, line.y, line.width - inset, 1),
                        &format!("{}{suffix}", item.name),
                        FG,
                    );
                }
                None => {}
            }
        }
        if selected_height > 0 {
            let label = picker
                .selected
                .iter()
                .map(|item| item.path.as_str())
                .collect::<Vec<_>>()
                .join(" · ");
            let row = Rect::new(area.x, y + viewport, area.width, selected_height);
            self.paragraph(
                row,
                &format!("已选：{}", clipped(&safe(&label), area.width as usize * 2)),
                GRAY,
            );
        }
    }
}

fn preview_summary(
    plan: &crate::protocol::Plan,
    decisions: &[Decision],
    operation: &Operation,
) -> String {
    if plan.metrics.is_empty()
        || !matches!(
            operation,
            Operation::Upload | Operation::Download | Operation::Sync(_)
        )
    {
        return plan.summary.clone();
    }
    let mut skipped = Vec::with_capacity(plan.metrics.len());
    let (mut added, mut replaced, mut ignored, mut conflicts, mut size, mut unknown) =
        (0, 0, 0, 0, 0u64, false);
    for (metric, decision) in plan.metrics.iter().zip(decisions) {
        let parent_skipped = metric.parent.is_some_and(|i| skipped.get(i) == Some(&true));
        let skip = *decision == Decision::Skip || parent_skipped;
        skipped.push(skip);
        if metric.kind == PlanKind::Empty || (!skip && metric.kind == PlanKind::Merge) {
            continue;
        }
        if skip {
            if metric.conflict && !parent_skipped {
                conflicts += 1;
            } else {
                ignored += 1;
            }
        } else {
            if *decision == Decision::Overwrite {
                replaced += 1;
            } else {
                added += 1;
            }
            if metric.kind == PlanKind::File {
                if let Some(n) = metric.size {
                    size = size.saturating_add(n);
                } else {
                    unknown = true;
                }
            }
        }
    }
    let extra = if unknown { "+未知" } else { "" };
    format!(
        "新增 {added} · 替换 {replaced} · 跳过 {ignored} · 冲突 {conflicts} · 预计 {}{extra}",
        super::bytes(size)
    )
}
