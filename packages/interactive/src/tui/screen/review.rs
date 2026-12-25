use super::super::app::{Cursor, Dialog, ReviewAction};
use super::{FG, GOLD, GRAY, Hit, RED, STRONG, Screen, actions::Action};
use crate::protocol::{Decision, Draft, Operation, Plan, PlanKind};
use ratatui::layout::Rect;

fn preview_summary(plan: &Plan, decisions: &[Decision], operation: &Operation) -> (String, usize) {
    if plan.metrics.is_empty()
        || !matches!(
            operation,
            Operation::Upload | Operation::Download | Operation::Sync(_)
        )
    {
        return (
            plan.summary.clone(),
            decisions.iter().filter(|d| **d != Decision::Skip).count(),
        );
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
    (
        format!(
            "新增 {added} · 替换 {replaced} · 跳过 {ignored} · 冲突 {conflicts} · 预计 {}{extra}",
            super::bytes(size)
        ),
        added + replaced,
    )
}

pub(super) fn bounds(draft: &Draft, plan: &Plan, conflict: bool) -> (u16, u16, &'static str) {
    if conflict {
        return (68, 22, "处理同步冲突");
    }
    let title = match draft.op {
        Operation::Download => "确认下载",
        Operation::Upload => "确认上传",
        Operation::Copy | Operation::Move | Operation::Rename => {
            let conflict = plan.metrics.iter().any(|m| m.conflict)
                || plan.rows.iter().any(|r| r.decision == Decision::Skip);
            match (&draft.op, conflict) {
                (Operation::Copy, true) => "复制冲突",
                (Operation::Move, true) => "移动冲突",
                (Operation::Rename, true) => "重命名冲突",
                (Operation::Copy, false) => "复制预览",
                (Operation::Move, false) => "移动预览",
                _ => "重命名预览",
            }
        }
        Operation::Mkdir => "确认新建目录",
        Operation::Sync(_) => "同步预览",
        Operation::Purge => return (68, 16, "永久删除"),
        Operation::Remove if plan.metrics.len() <= 3 && draft.sources.len() <= 3 => {
            return (62, 14, "移入回收站");
        }
        Operation::Remove => return (68, 16, "移入回收站"),
        Operation::Restore => return (68, 16, "还原"),
    };
    (74, 14 + 2 * plan.rows.len().clamp(2, 6) as u16, title)
}

fn trash_summary(draft: &Draft, decisions: &[Decision]) -> String {
    let selected = draft
        .sources
        .iter()
        .zip(decisions)
        .filter(|(_, choice)| **choice != Decision::Skip);
    let count = selected.clone().count();
    match draft.op {
        Operation::Remove => {
            let directories = selected.filter(|(item, _)| item.dir).count();
            let files = count - directories;
            match (directories, files) {
                (0, _) => format!("已选 {count} 项"),
                (_, 0) => format!("回收 {directories} 个目录及其子项。"),
                _ => format!("回收 {directories} 个目录及其子项、{files} 个文件。"),
            }
        }
        Operation::Purge => format!("将永久删除 {count} 项"),
        _ => format!("将还原 {count} 项"),
    }
}

fn page_info(plan: &Plan) -> String {
    if plan.metrics.len() <= crate::protocol::PLAN_PAGE {
        return String::new();
    }
    format!(
        "[ ] 翻页  {}–{} / {} · 确认全部页",
        plan.offset + 1,
        plan.offset + plan.rows.len(),
        plan.metrics.len()
    )
}

fn label(decision: &Decision) -> &'static str {
    match decision {
        Decision::Apply => "执行",
        Decision::Skip => "跳过",
        Decision::KeepBoth => "保留两份",
        Decision::Rename(_) => "另存",
        Decision::Overwrite => "替换",
    }
}

impl Screen<'_, '_> {
    pub(super) fn review(&mut self, area: Rect, dialog: &mut Dialog) {
        let Dialog::Review {
            draft,
            plan,
            decisions,
            summary,
            conflict_task,
            cursor,
            button,
        } = dialog
        else {
            return;
        };
        // 翻页和移动光标不改变决策，避免每帧遍历整个计划。
        let (text, danger, count) = summary.get_or_insert_with(|| {
            let (text, count) = if matches!(
                draft.op,
                Operation::Remove | Operation::Restore | Operation::Purge
            ) {
                (trash_summary(draft, decisions), 0)
            } else {
                preview_summary(plan, decisions, &draft.op)
            };
            let danger = matches!(draft.op, Operation::Remove | Operation::Purge)
                || decisions.contains(&Decision::Overwrite);
            (text, danger, count)
        });
        let conflict = conflict_task.is_some();
        let upload = draft.op == Operation::Upload && !conflict;
        let upload_label;
        let action = match draft.op {
            Operation::Purge => "确认删除",
            Operation::Remove => "确认移入",
            Operation::Restore => "确认还原",
            _ if conflict && *danger => "确认覆盖",
            _ if conflict => "确认",
            _ if *danger => "确认替换",
            Operation::Upload => {
                upload_label = format!("上传 {count} 项");
                &upload_label
            }
            Operation::Download => "开始下载",
            Operation::Copy => "确认复制",
            Operation::Move => "确认移动",
            Operation::Mkdir => "确认创建",
            Operation::Rename => label(&decisions[0]),
            Operation::Sync(_) => "确认同步",
        };
        let actions: Vec<_> = ReviewAction::buttons(draft, conflict)
            .iter()
            .enumerate()
            .map(|(i, &choice)| {
                let label = match choice {
                    ReviewAction::Cancel => "取消",
                    ReviewAction::Retarget => "更改目标",
                    ReviewAction::Commit => action,
                };
                Action::new(choice.shortcut().1, label, Hit::DialogButton(i))
                    .danger(*danger && choice == ReviewAction::Commit)
            })
            .collect();
        let divider = self.actions(area, &actions, Some(*button));
        let hint_y = divider - 1;
        let hint = match (&draft.op, !conflict) {
            _ if conflict => "↑↓ 或数字键选择   ←→ 选择操作   Enter 确认",
            (Operation::Upload, true) if plan.rows.len() == 1 => {
                "空格 切换处理   退格 返回选择   ←→ 选择操作   Enter 确认"
            }
            (Operation::Upload, true) => "↑↓ 移动   空格 切换处理   退格 返回选择   ←→ 选择操作",
            (Operation::Download | Operation::Copy | Operation::Move, true) => {
                "Space 选择冲突处理  ·  t 更改目标  ·  ←→ 选操作"
            }
            _ if plan.rows.iter().any(|r| r.choices.len() > 1) => {
                "Space 切换处理  ·  ←→ 选择按钮  ·  Enter 执行"
            }
            _ => "↑↓ 查看项目   ←→ 选择操作   Enter 确认",
        };
        if !self.submitting {
            self.text(Rect::new(area.x, hint_y, area.width, 1), hint, GRAY);
        }
        if conflict && let [row] = plan.rows.as_slice() {
            self.conflict(
                area,
                row,
                &decisions[plan.offset],
                draft.op == Operation::Upload,
            );
            return;
        }
        let body = Rect {
            height: hint_y - area.y,
            ..area
        };
        if matches!(
            draft.op,
            Operation::Remove | Operation::Restore | Operation::Purge
        ) {
            if draft.op == Operation::Remove
                && let [item] = draft.sources.as_slice()
            {
                self.subject(area, item, super::details::parent(item));
                if decisions.first() == Some(&Decision::Skip) || item.dir {
                    let state = if decisions.first() == Some(&Decision::Skip) {
                        "已跳过"
                    } else {
                        text
                    };
                    self.text(Rect::new(area.x, area.y + 2, area.width, 1), state, GOLD);
                }
                self.text(
                    Rect::new(area.x, area.y + 4, area.width, 1),
                    "移入后可在回收站还原，到期后永久删除。",
                    GRAY,
                );
                return;
            }
            self.text(area, text, STRONG);
            self.text(
                Rect::new(area.x, area.y + 1, area.width, 1),
                &page_info(plan),
                GRAY,
            );
            let warning = match draft.op {
                Operation::Remove => "移入后可在回收站还原，到期后永久删除。",
                Operation::Purge => "永久删除后无法恢复。目录操作包含子项。",
                _ => "按所选回收站条目还原，实际落点由云端确认。",
            };
            self.text(
                Rect::new(area.x, hint_y - 1, area.width, 1),
                warning,
                if draft.op == Operation::Purge {
                    RED
                } else {
                    GRAY
                },
            );
            self.plan_rows(
                Rect {
                    y: area.y + 2,
                    height: body.height - 3,
                    ..area
                },
                plan,
                cursor,
                decisions,
                1,
            );
            return;
        }
        let ink = if *danger { RED } else { STRONG };
        if let Operation::Sync(rule) = &draft.op {
            let (from, to) = if rule.upload {
                (&rule.local, &rule.cloud)
            } else {
                (&rule.cloud, &rule.local)
            };
            self.path(
                area,
                &format!("{from} → {to}  ·  每 {} 分钟", rule.interval_minutes),
                ink,
            );
        } else {
            let (label, inset) = if upload {
                ("上传到", 8)
            } else {
                ("目标", 6)
            };
            self.text(area, label, GRAY);
            self.path(
                Rect::new(area.x + inset, area.y, area.width - inset, 1),
                &draft.target,
                ink,
            );
        }
        let mut info = page_info(plan);
        let mut summary = text.clone();
        if let Some(space) = plan.available {
            let value = format!("  可用 {}", super::bytes(space));
            if super::width(&summary) + super::width(&value) > area.width {
                info.push_str(&value);
            } else {
                summary.push_str(&value);
            }
        }
        self.text(
            Rect::new(area.x, area.y + 1, area.width, 1),
            &summary,
            if *danger { RED } else { GRAY },
        );

        if let Operation::Sync(rule) = &draft.op
            && !rule.excludes.is_empty()
        {
            info.push_str(&format!("  排除 {}", rule.excludes.join("、")));
        }
        let mut y = area.y + 2;
        if !info.is_empty() {
            self.text(Rect::new(area.x, y, area.width, 1), &info, GRAY);
            y += 1;
        }
        self.divider(area, y);
        y += 1;
        if upload {
            let body = Rect {
                y: y + 1,
                height: hint_y - y - 1,
                ..area
            };
            self.upload_rows(body, plan, cursor, decisions);
            return;
        }
        self.plan_rows(
            Rect {
                y,
                height: hint_y - y,
                ..area
            },
            plan,
            cursor,
            decisions,
            2,
        );
    }

    fn upload_rows(
        &mut self,
        area: Rect,
        plan: &Plan,
        cursor: &mut Cursor,
        decisions: &[Decision],
    ) {
        let capacity = area.height.div_ceil(2) as usize;
        cursor.fit(plan.rows.len(), capacity);
        for (i, row) in plan.rows.iter().enumerate().skip(cursor.top).take(capacity) {
            let y = area.y + 2 * (i - cursor.top) as u16;
            let line = Rect::new(area.x - 1, y, area.width + 2, 1);
            self.hit(line, Hit::PlanRow(i));
            if i == cursor.index {
                self.highlight(line);
                self.text(Rect::new(area.x, y, 1, 1), "›", STRONG);
            }
            let index = plan.offset + i;
            let (status, ink) = match &decisions[index] {
                Decision::Skip if plan.metrics.get(index).is_some_and(|m| m.conflict) => {
                    ("同名，跳过".into(), GOLD)
                }
                Decision::Skip => ("跳过".into(), GOLD),
                Decision::Apply if row.note == "新增" || row.note.is_empty() => {
                    (super::size(&row.source), GRAY)
                }
                Decision::Apply => (row.note.clone(), GRAY),
                Decision::Rename(name) => (format!("另存为 {name}"), FG),
                Decision::Overwrite => ("替换".into(), RED),
                Decision::KeepBoth => ("保留两份".into(), FG),
            };
            let status = super::clipped(&super::safe(&status), area.width as usize / 2);
            self.path(
                Rect::new(area.x + 2, y, area.width - 4 - super::width(&status), 1),
                &row.source.path,
                FG,
            );
            self.right(area.right(), y, &status, ink);
        }
    }

    fn plan_rows(
        &mut self,
        area: Rect,
        plan: &Plan,
        cursor: &mut Cursor,
        decisions: &[Decision],
        stride: u16,
    ) {
        let capacity = (area.height / stride) as usize;
        cursor.fit(plan.rows.len(), capacity);
        for (offset, row) in plan.rows.iter().skip(cursor.top).take(capacity).enumerate() {
            let index = cursor.top + offset;
            let line = Rect::new(area.x, area.y + offset as u16 * stride, area.width, stride);
            self.hit(line, Hit::PlanRow(index));
            if index == cursor.index {
                self.option(line);
                self.text(line, "›", STRONG);
            }
            let decision = &decisions[plan.offset + index];
            let color = match decision {
                Decision::Overwrite => RED,
                Decision::Skip => GOLD,
                _ => FG,
            };
            self.right(line.right() - 1, line.y, label(decision), color);
            self.path(
                Rect::new(line.x + 2, line.y, line.width - 13, 1),
                &row.source.path,
                FG,
            );
            if stride == 1 {
                continue;
            }
            let note = match decision {
                Decision::Rename(name) => format!("另存为 {name}"),
                _ if row.note.is_empty() => row.target.clone(),
                _ => format!("{} · {}", row.target, row.note),
            };
            self.path(
                Rect::new(line.x + 2, line.y + 1, line.width - 3, 1),
                &note,
                GRAY,
            );
        }
    }
}
