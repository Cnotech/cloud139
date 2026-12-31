use super::super::app::{Cursor, Dialog, ReviewAction};
use super::{FG, GOLD, GRAY, Hit, RED, STRONG, Screen, actions::Action};
use crate::protocol::{Decision, Draft, Operation, Plan, PlanKind};
use ratatui::layout::Rect;

pub(super) fn preview_summary(
    plan: &Plan,
    decisions: &[Decision],
    operation: &Operation,
) -> (String, usize) {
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
    let mut deferred = 0;
    let mut skipped = Vec::with_capacity(plan.metrics.len());
    let (mut added, mut replaced, mut ignored, mut conflicts, mut size, mut unknown) =
        (0, 0, 0, 0, 0u64, false);
    for (metric, decision) in plan.metrics.iter().zip(decisions) {
        let parent_skipped = metric.parent.is_some_and(|i| skipped.get(i) == Some(&true));
        let skip = *decision == Decision::Skip || parent_skipped;
        skipped.push(skip);
        if metric.kind == PlanKind::Deferred {
            deferred += 1;
            continue;
        }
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
    let count = added + replaced;
    let mut parts = Vec::new();
    let mut add_counts = |counts: &[(&str, usize)], unit: &str| {
        parts.extend(
            counts
                .iter()
                .filter(|(_, n)| *n > 0)
                .map(|(label, n)| format!("{label} {n}{unit}")),
        );
    };
    let transfer = match operation {
        Operation::Download => {
            add_counts(
                &[("替换", replaced), ("跳过", ignored), ("冲突", conflicts)],
                "",
            );
            Some("下载")
        }
        Operation::Upload => {
            add_counts(&[("替换", replaced), ("跳过", ignored + conflicts)], " 项");
            Some("上传")
        }
        _ => {
            add_counts(
                &[
                    ("新增", added),
                    ("替换", replaced),
                    ("跳过", ignored),
                    ("冲突", conflicts),
                    ("暂缓", deferred),
                ],
                "",
            );
            None
        }
    };
    let estimate = || {
        if unknown && size == 0 {
            "大小未知".into()
        } else {
            format!(
                "预计 {}{}",
                super::bytes(size),
                if unknown { "+未知" } else { "" }
            )
        }
    };
    if let Some(label) = transfer {
        let summary = if count == 0 {
            format!("无需{label}")
        } else {
            format!("{label} {count} 项 · {}", estimate())
        };
        parts.insert(0, summary);
    } else if count > 0 {
        parts.push(estimate());
    } else if parts.is_empty() {
        parts.push("暂无需要同步的内容".into());
    }
    (parts.join(" · "), count)
}

pub(super) fn download_height(count: usize, row_gap: u16) -> u16 {
    // 一项时保留路径、统计和操作栏，更多条目按终端行距扩展。
    let extra = count
        .saturating_sub(1)
        .saturating_mul(1 + usize::from(row_gap));
    14 + extra.min(12) as u16
}

pub(super) fn bounds(
    draft: &Draft,
    plan: &Plan,
    conflict: bool,
    row_gap: u16,
) -> (u16, u16, &'static str) {
    if conflict {
        return super::conflict::bounds(row_gap);
    }
    let title = match draft.op {
        Operation::Download => {
            return (
                74,
                download_height(plan.metrics.len().max(plan.rows.len()), row_gap)
                    + u16::from(plan.has_conflict_choices()),
                "确认下载",
            );
        }
        Operation::Upload => return (74, 18, "确认上传"),
        Operation::SaveShare | Operation::Copy | Operation::Move | Operation::Rename => {
            let conflict = plan.metrics.iter().any(|m| m.conflict)
                || plan.rows.iter().any(|r| r.decision == Decision::Skip);
            match (&draft.op, conflict) {
                (Operation::SaveShare, _) => "转存预览",
                (Operation::Copy, true) => "复制冲突",
                (Operation::Move, true) => "移动冲突",
                (Operation::Rename, true) => "重命名冲突",
                (Operation::Copy, false) => "复制预览",
                (Operation::Move, false) => "移动预览",
                _ => "重命名预览",
            }
        }
        Operation::Mkdir => "确认新建文件夹",
        Operation::Sync(_) => return (76, 22, "新建同步规则"),
        Operation::Remove | Operation::Purge | Operation::Restore => return trash_bounds(draft),
    };
    (74, 14 + 2 * plan.rows.len().clamp(2, 6) as u16, title)
}

pub(super) fn trash_bounds(draft: &Draft) -> (u16, u16, &'static str) {
    let title = match draft.op {
        Operation::Purge => "永久删除",
        Operation::Remove => "移入回收站",
        Operation::Restore => "还原",
        _ => unreachable!(),
    };
    if draft.sources.len() <= 2 {
        (62, 14, title)
    } else {
        (68, 16, title)
    }
}

fn trash_summary(draft: &Draft, decisions: Option<&[Decision]>) -> (String, usize) {
    let mut dirs = 0;
    let mut files = 0;
    for (i, item) in draft.sources.iter().enumerate() {
        if decisions.and_then(|d| d.get(i)) == Some(&Decision::Skip) {
            continue;
        }
        if item.dir { dirs += 1 } else { files += 1 }
    }
    let scope = match (dirs, files) {
        (0, _) => format!("{files} 个文件"),
        (_, 0) => format!("{dirs} 个目录"),
        _ => format!("{dirs} 个目录和 {files} 个文件"),
    };
    let text = match draft.op {
        Operation::Remove if dirs > 0 => format!("将移入 {scope}及其子项"),
        Operation::Remove => format!("将移入 {scope}"),
        Operation::Purge => format!("将永久删除 {scope}"),
        _ => format!("将还原 {scope}"),
    };
    (text, dirs)
}

fn page_info(plan: &Plan, confirm: bool) -> String {
    if plan.metrics.len() <= crate::protocol::PLAN_PAGE {
        return String::new();
    }
    format!(
        "已加载 {} / {} 项{}",
        plan.rows.len(),
        plan.metrics.len(),
        if confirm { " · 确认全部" } else { "" }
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

// 同一目录的传输来源只在标题显示一次，跨目录选择仍保留各自的路径。
fn transfer_base(draft: &Draft) -> Option<&str> {
    let base = super::super::app::service_parent(&draft.sources.first()?.path)?;
    draft
        .sources
        .iter()
        .all(|item| super::super::app::service_parent(&item.path) == Some(base))
        .then_some(base)
}
pub(super) fn transfer_path<'a>(base: Option<&str>, path: &'a str) -> &'a str {
    base.and_then(|base| path.strip_prefix(base))
        .map(|s| s.trim_start_matches(['/', '\\']))
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

impl Screen<'_, '_> {
    pub(super) fn transfer_heading<'a>(&mut self, area: Rect, draft: &'a Draft) -> Option<&'a str> {
        let base = transfer_base(draft);
        let target = if draft.share_download() {
            "服务主机"
        } else if draft.op == Operation::Download {
            "下载到"
        } else {
            "上传到"
        };
        for (offset, label, path) in [
            (
                0,
                if draft.share_download() {
                    "分享源"
                } else {
                    "来源"
                },
                base.unwrap_or("多个目录"),
            ),
            (1, target, draft.target.as_str()),
        ] {
            let inset = if draft.share_download() { 10 } else { 8 };
            self.text(Rect::new(area.x, area.y + offset, inset, 1), label, GRAY);
            self.path(
                Rect::new(area.x + inset, area.y + offset, area.width - inset, 1),
                path,
                STRONG,
            );
        }
        base
    }

    pub(super) fn trash_heading(
        &mut self,
        area: Rect,
        draft: &Draft,
        summary: Option<(&str, usize)>,
    ) {
        let initial;
        let (title, dirs) = if let Some(summary) = summary {
            summary
        } else {
            initial = trash_summary(draft, None);
            (initial.0.as_str(), initial.1)
        };
        self.text(area, title, STRONG);
        let (warning, color) = match draft.op {
            Operation::Purge if dirs > 0 => ("⚠ 包含目录下的全部子项，删除后无法恢复。", RED),
            Operation::Purge => ("⚠ 删除后无法恢复。", RED),
            Operation::Remove => ("移入后可在回收站中还原，到期后永久删除。", GRAY),
            _ if dirs > 0 => ("包含目录下的全部子项。还原位置由云端确认。", GRAY),
            _ => ("还原位置由云端确认。", GRAY),
        };
        self.text(Rect::new(area.x, area.y + 1, area.width, 1), warning, color);
        self.divider(area, area.y + 2);
    }

    pub(super) fn review(
        &mut self,
        area: Rect,
        dialog: &mut Dialog,
        error: Option<&str>,
        escape: &str,
    ) {
        let failed = error.is_some();
        let Dialog::Review {
            draft,
            plan,
            decisions,
            summary,
            loading,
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
                trash_summary(draft, Some(decisions))
            } else {
                preview_summary(plan, decisions, &draft.op)
            };
            let danger = matches!(draft.op, Operation::Remove | Operation::Purge)
                || decisions.contains(&Decision::Overwrite);
            (text, danger, count)
        });
        let conflict = conflict_task.is_some();
        let download = draft.op == Operation::Download && !conflict;
        let upload = draft.op == Operation::Upload && !conflict;
        let upload_label;
        let action = match draft.op {
            Operation::Purge => "确认删除",
            Operation::Remove => "确认移入",
            Operation::Restore => "确认还原",
            _ if conflict && *danger => "确认覆盖",
            _ if conflict => "确认",
            _ if *danger => "确认替换",
            Operation::Upload | Operation::Download if *count == 0 => "确认",
            Operation::Upload => {
                upload_label = format!("上传 {count} 项");
                &upload_label
            }
            Operation::Download => "开始下载",
            Operation::SaveShare => "确认转存",
            Operation::Copy => "确认复制",
            Operation::Move => "确认移动",
            Operation::Mkdir => "确认创建",
            Operation::Rename => label(&decisions[0]),
            Operation::Sync(_) => "立即创建",
        };
        let paging = loading.is_some();
        let actions: Vec<_> = ReviewAction::buttons(draft, conflict, failed, paging)
            .iter()
            .enumerate()
            .map(|(i, &choice)| {
                let label = match choice {
                    ReviewAction::Advanced => "高级",
                    ReviewAction::Cancel => escape,
                    ReviewAction::Back => "上一步",
                    ReviewAction::DownloadTarget => "更换目录",
                    ReviewAction::Retarget => "更改目标",
                    ReviewAction::Recheck => "重新检查",
                    ReviewAction::Commit => action,
                };
                Action::new(choice.shortcut().1, label, Hit::DialogButton(i))
                    .danger(*danger && choice == ReviewAction::Commit)
            })
            .collect();
        let feedback = self.actions(area, &actions, Some(*button));
        let hint_y = feedback.y;
        let trash = matches!(
            draft.op,
            Operation::Purge | Operation::Restore | Operation::Remove
        );
        let page = crate::protocol::PLAN_PAGE;
        let first = cursor.index / page * page;
        let can_change = !trash
            && (first..(first + page).min(plan.rows.len())).any(|i| plan.can_change_conflict(i));
        if !self.operation_feedback(feedback, error) {
            let hint = if paging {
                "正在加载更多…"
            } else if !can_change {
                ""
            } else if conflict {
                "↑↓ 选择处理方式"
            } else {
                "Space 切换冲突处理"
            };
            self.text(feedback, hint, if paging { GOLD } else { GRAY });
        }
        if conflict && let [row] = plan.rows.as_slice() {
            self.conflict(
                area,
                row,
                &decisions[plan.offset],
                draft.op == Operation::Upload,
                can_change,
            );
            return;
        }
        if trash {
            self.trash_heading(area, draft, Some((text, *count)));
            if !failed && !self.submitting && !paging {
                self.text(feedback, &page_info(plan, true), GRAY);
            }
            self.plan_rows(
                Rect {
                    y: area.y + 3,
                    height: hint_y.saturating_sub(area.y + 3),
                    ..area
                },
                plan,
                cursor,
                decisions,
                &draft.op,
            );
            return;
        }
        let mut info = page_info(plan, !paging && !failed && !self.submitting);
        if download {
            let base = self.transfer_heading(area, draft);
            let mut y = area.y + 3;
            self.download_summary(
                Rect::new(area.x, y, area.width, 1),
                text,
                plan.available,
                *danger,
            );
            y += 1;
            if !info.is_empty() {
                self.text(Rect::new(area.x, y, area.width, 1), &info, GRAY);
                y += 1;
            }
            self.divider(area, y);
            let body = Rect {
                y: y + 1,
                height: hint_y.saturating_sub(y + 1),
                ..area
            };
            self.transfer_rows(body, plan, cursor, decisions, base, true);
            return;
        }
        let ink = if *danger { RED } else { STRONG };
        let mut area = area;
        let mut base = None;
        if upload {
            base = self.transfer_heading(area, draft);
            area.y += 1;
            area.height -= 1;
        } else if let Operation::Sync(rule) = &draft.op {
            let (from, to) = super::rule_paths(rule);
            self.text(
                area,
                &format!(
                    "{} · {}",
                    rule.name,
                    super::details::interval(rule.interval_minutes)
                ),
                ink,
            );
            for (i, (label, path)) in [("来源", from), ("目标", to)].into_iter().enumerate() {
                let y = area.y + 1 + i as u16;
                self.text(Rect::new(area.x, y, 5, 1), label, GRAY);
                self.tail_text(Rect::new(area.x + 6, y, area.width - 6, 1), &path, FG);
            }
            area.y += 3;
            area.height -= 3;
            self.text(area, "首次同步", STRONG);
        } else {
            let (label, inset) = ("目标", 6);
            self.text(area, label, GRAY);
            self.path(
                Rect::new(area.x + inset, area.y, area.width - inset, 1),
                &draft.target,
                ink,
            );
        }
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
            info.push_str(&format!(
                "  排除 {}",
                super::details::exclusions(&rule.excludes)
            ));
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
            self.transfer_rows(body, plan, cursor, decisions, base, false);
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
            &draft.op,
        );
    }

    fn download_summary(&mut self, line: Rect, text: &str, available: Option<u64>, danger: bool) {
        let ink = if danger { RED } else { FG };
        let space = available.map(|n| format!("可用 {}", super::bytes(n)));
        let limit = line.width - space.as_ref().map_or(0, |s| super::width(s) + 2);
        let mut first = line;
        let mut summary = text;
        // 大批量下载的统计过长时借用上方空行，按完整字段换行。
        if super::width(text) > limit
            && let Some((split, separator)) = text
                .rmatch_indices(" · ")
                .find(|(pos, _)| super::width(&text[..*pos]) <= limit)
        {
            first.y -= 1;
            summary = &text[..split];
            self.text(line, &text[split + separator.len()..], ink);
        }
        self.text(
            Rect {
                width: limit,
                ..first
            },
            summary,
            ink,
        );
        if let Some(space) = space {
            self.right(line.right(), first.y, &space, GRAY);
        }
    }

    fn transfer_rows(
        &mut self,
        area: Rect,
        plan: &Plan,
        cursor: &mut Cursor,
        decisions: &[Decision],
        base: Option<&str>,
        download: bool,
    ) {
        let stride = 1 + self.row_gap;
        let capacity = area.height.div_ceil(stride) as usize;
        cursor.fit(plan.rows.len(), capacity);
        for (i, row) in plan.rows.iter().enumerate().skip(cursor.top).take(capacity) {
            let y = area.y + stride * (i - cursor.top) as u16;
            let line = Rect::new(area.x - 1, y, area.width + 2, 1);
            self.hit(line, Hit::PlanRow(i));
            if i == cursor.index {
                self.highlight(line);
                self.text(Rect::new(area.x, y, 1, 1), "›", STRONG);
            }
            let index = plan.offset + i;
            let (status, ink) = match &decisions[index] {
                Decision::Skip if download && plan.is_conflict(i) => ("同名跳过".into(), GOLD),
                Decision::Skip if plan.metrics.get(index).is_some_and(|m| m.conflict) => {
                    ("同名 · 跳过".into(), GOLD)
                }
                Decision::Skip => ("跳过".into(), GOLD),
                Decision::Apply if download && row.note.is_empty() => ("新增".into(), GRAY),
                Decision::Apply if download => (row.note.clone(), GRAY),
                Decision::Apply if row.note == "新增" || row.note.is_empty() => {
                    (format!("上传 · {}", super::size(&row.source)), GRAY)
                }
                Decision::Apply => (row.note.clone(), GRAY),
                Decision::Rename(name) => (format!("另存为 {name}"), FG),
                Decision::Overwrite => ("替换".into(), RED),
                Decision::KeepBoth => ("保留两份".into(), FG),
            };
            let status = super::clipped(&super::safe(&status), area.width as usize / 2);
            let mut end = area.right() - super::width(&status);
            if download && plan.metrics.len().max(plan.rows.len()) > 1 {
                let size_end = end.min(area.right() - 8) - 2;
                self.right(size_end, y, &super::size(&row.source), GRAY);
                end = size_end - 10;
            }
            let path = transfer_path(base, &row.source.path);
            let directory;
            let path = if download && row.source.dir {
                directory = format!("{path}/");
                &directory
            } else {
                path
            };
            self.path(Rect::new(area.x + 2, y, end - area.x - 4, 1), path, FG);
            self.right(area.right(), y, &status, ink);
        }
    }

    fn plan_rows(
        &mut self,
        area: Rect,
        plan: &Plan,
        cursor: &mut Cursor,
        decisions: &[Decision],
        op: &Operation,
    ) {
        if matches!(op, Operation::Sync(_))
            && let [metric] = plan.metrics.as_slice()
            && metric.kind == PlanKind::Empty
            && let [row] = plan.rows.as_slice()
        {
            self.text(area, &row.note, GRAY);
            return;
        }
        let height = if matches!(
            op,
            Operation::Purge | Operation::Restore | Operation::Remove
        ) {
            1
        } else {
            2
        };
        let stride = height + self.row_gap;
        let capacity = ((area.height + self.row_gap) / stride) as usize;
        cursor.fit(plan.rows.len(), capacity);
        for (offset, row) in plan.rows.iter().skip(cursor.top).take(capacity).enumerate() {
            let index = cursor.top + offset;
            let line = Rect::new(area.x, area.y + offset as u16 * stride, area.width, height);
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
            if height == 1 && *decision == Decision::Apply {
                self.right(line.right() - 1, line.y, &super::size(&row.source), GRAY);
            } else {
                let action = if plan
                    .metrics
                    .get(index)
                    .is_some_and(|m| m.kind == PlanKind::Deferred)
                {
                    "暂缓"
                } else {
                    label(decision)
                };
                self.right(line.right() - 1, line.y, action, color);
            }
            let mut source = super::files::label(&row.source, height != 1);
            if height == 1 && self.emoji {
                source = format!("{} {source}", super::files::icon(&row.source));
            }
            if matches!(op,Operation::Sync(rule) if !rule.upload) {
                source.insert_str(0, "cloud:");
            }
            self.path(
                Rect::new(line.x + 2, line.y, line.width - 13, 1),
                &source,
                FG,
            );
            if height == 1 {
                continue;
            }
            let target = if matches!(op,Operation::Sync(rule) if rule.upload) {
                format!("cloud:{}", row.target)
            } else {
                cloud139::display_path(&row.target).to_owned()
            };
            let note = match decision {
                Decision::Rename(name) => format!("另存为 {name}"),
                _ if row.note.is_empty() => target,
                _ => format!("{target} · {}", row.note),
            };
            self.tail_text(
                Rect::new(line.x + 2, line.y + 1, line.width - 3, 1),
                &note,
                GRAY,
            );
        }
    }
}
