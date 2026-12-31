use super::{
    App, FG, GOLD, GRAY, STRONG, Screen, Status, UNITS, amount, bytes, clipped, status, unit_for,
    width,
};
use crate::protocol::Operation;
use ratatui::{
    layout::Rect,
    style::Color,
    text::{Line, Span},
};

impl Screen<'_, '_> {
    pub(super) fn transfers(&mut self, area: Rect, app: &mut App) {
        let x = area.x + 3;
        let right = area.right() - 3;
        let bottom = area.bottom() - 2;
        let mut parts = Vec::new();
        if app.filter != crate::protocol::Filter::All
            && !(app.rule_scope.is_some() && app.filter == crate::protocol::Filter::Unknown)
        {
            parts.push(format!("筛选：{}", app.filter.label()));
        }
        let filtering = app.loading_filter();
        if app.pending_tasks.is_some() && !filtering {
            parts.insert(0, "正在加载更多…".into());
        }
        let label = parts.join(" · ");
        self.text(
            Rect::new(x, bottom, 18, 1),
            &format!("并行任务数 {}", app.limit),
            GRAY,
        );
        self.right(
            right,
            bottom,
            &clipped(&label, (right - x - 18).into()),
            GRAY,
        );
        if filtering {
            self.center(area, "正在加载…", GRAY);
            return;
        }
        let count = app.filtered_tasks().count();
        app.transfer.fit(count, usize::from(area.height));
        if count == 0 {
            if app.pending_tasks.is_none() {
                self.center(area, "暂无传输任务", GRAY);
            }
            return;
        }
        let tasks: Vec<_> = app.filtered_tasks().collect();
        // 顶部滚出分组后仍显示分组标题，按实际占用行数保证当前项可见。
        let layout = |start: usize| {
            let mut rows = Vec::new();
            let mut previous = None;
            let mut y = area.y + 2;
            for (index, task) in tasks.iter().enumerate().skip(start) {
                let header = if previous != Some((task.status, task.evidence.blocked)) {
                    if previous.is_some() && self.row_gap == 0 {
                        y += 1;
                    }
                    let line = y;
                    y += 1 + self.row_gap;
                    Some(line)
                } else {
                    None
                };
                let compact = matches!(task.status, Status::Done | Status::Cancelled);
                let height = if compact { 1 } else { 2 };
                if y + height > bottom {
                    break;
                }
                rows.push((index, header, y, height));
                y += height + self.row_gap;
                previous = Some((task.status, task.evidence.blocked));
            }
            rows
        };
        let mut top = app.transfer.index.saturating_sub(usize::from(area.height));
        let mut rows = layout(top);
        while top < app.transfer.index && rows.last().is_none_or(|row| row.0 < app.transfer.index) {
            top += 1;
            rows = layout(top);
        }
        for (index, header, y, height) in rows {
            let task = tasks[index];
            if let Some(line) = header {
                let total = tasks
                    .iter()
                    .filter(|t| {
                        t.status == task.status && t.evidence.blocked == task.evidence.blocked
                    })
                    .count();
                let group =
                    if app.rule_scope.is_some() && app.filter == crate::protocol::Filter::Unknown {
                        if task.evidence.blocked {
                            "依赖受阻"
                        } else if task.status == Status::Deferred {
                            "持续暂缓"
                        } else if task.status == Status::Skipped {
                            "同步冲突"
                        } else if task.status == Status::Unknown {
                            "结果未确认"
                        } else {
                            "传输失败"
                        }
                    } else {
                        status(task.status)
                    };
                self.group(area, line, &format!("{group}  {total}"), "");
            }
            let row = Rect::new(x - 1, y, area.width - 4, height);
            let focused = !app.nav && app.tools.is_none() && index == app.transfer.index;
            self.entry(row, index, focused);
            if focused {
                self.text(Rect::new(x, y, 1, 1), "›", STRONG);
            }
            // 光标、方向和名称分别占固定列，移动焦点时不改变对齐。
            let x = x + 2;
            let direction = match task.op {
                Operation::Upload => "⬆\u{fe0e}",
                Operation::Download => "⬇\u{fe0e}",
                _ => "·",
            };
            self.text(Rect::new(x, y, 1, 1), direction, GRAY);
            let mut end = right;
            let rate = app.rates.speed(task).filter(|r| *r > 0);
            if matches!(
                task.status,
                Status::Waiting | Status::Running | Status::Paused
            ) {
                if let Some(rate) = rate {
                    let mut stats = format!("{}/s", bytes(rate));
                    if let Some(total) = task.total.filter(|n| *n > task.bytes) {
                        let seconds = (total - task.bytes).div_ceil(rate);
                        stats.push_str(&format!("   剩余 {:02}:{:02}", seconds / 60, seconds % 60));
                    }
                    self.right(end, y, &stats, GRAY);
                    end -= width(&stats) + 3;
                }
            } else if height == 1
                && let Some(total) = task.total
            {
                let size = bytes(total);
                self.right(end, y, &size, GRAY);
                end -= width(&size) + 3;
            }
            let color = if matches!(task.status, Status::Failed | Status::Unknown) {
                GOLD
            } else {
                FG
            };
            let mut name_x = x + 3;
            if task.rule.is_some() && app.rule_scope.is_none() {
                let tag = "[同步]";
                self.text(
                    Rect::new(name_x, y, width(tag), 1),
                    tag,
                    Color::Rgb(137, 185, 201),
                );
                name_x += width(tag) + 1;
            }
            self.text(
                Rect::new(name_x, y, end.saturating_sub(name_x), 1),
                &task.name,
                color,
            );
            if height > 1 {
                let line = Rect::new(x + 3, y + 1, right - x - 3, 1);
                if app.rule_scope.is_some()
                    && app.filter == crate::protocol::Filter::Unknown
                    && !task.detail.is_empty()
                {
                    self.text(line, &task.detail, GRAY);
                } else if let Some(total) = task.total.filter(|n| *n > 0) {
                    self.progress(line, task.bytes, total, task.status);
                } else {
                    self.text(
                        line,
                        &format!("{}  {}", bytes(task.bytes), task.detail),
                        GRAY,
                    );
                }
            }
        }
        app.transfer.top = top;
    }

    fn progress(&mut self, area: Rect, done: u64, total: u64, status: Status) {
        let unit = unit_for(total);
        let amount = format!(
            "{} / {} {}",
            amount(done, unit),
            amount(total, unit),
            UNITS[unit]
        );
        let label = width(&amount).clamp(14, area.width - 14);
        // 列表在进度条后留出百分比和传输量，详情弹窗单独使用整行。
        let bar = Rect {
            width: area.width - label - 8,
            ..area
        };
        let percent = self.progress_bar(bar, done, total, status);
        let ink = if status == Status::Paused { GRAY } else { FG };
        self.right(area.right() - label - 2, area.y, &percent, ink);
        self.right(area.right(), area.y, &amount, GRAY);
    }

    pub(super) fn progress_bar(
        &mut self,
        area: Rect,
        done: u64,
        total: u64,
        status: Status,
    ) -> String {
        let cells = area.width - 2;
        let paused = status == Status::Paused;
        // 只有已确认完成的任务可以显示零字节的满进度条。
        let (done, total) = match (status, total) {
            (Status::Done, _) => (1, 1),
            (_, 0) => (0, 1),
            _ => (done, total),
        };
        let fraction = (done as f64 / total as f64).min(1.0);
        let tip = u16::from(done > 0 && done < total);
        let filled = ((fraction * f64::from(cells)).round() as u16).clamp(tip, cells - tip);
        let ink = if paused { GRAY } else { FG };
        let edge = self.style(GRAY);
        self.line(
            area,
            Line::from(vec![
                Span::styled("[", edge),
                Span::styled("=".repeat((filled - tip).into()), self.style(ink)),
                Span::styled(
                    ">".repeat(tip.into()),
                    self.style(if paused { GRAY } else { STRONG }),
                ),
                Span::styled(
                    "-".repeat((cells - filled).into()),
                    self.style(Color::Rgb(101, 101, 101)),
                ),
                Span::styled("]", edge),
            ]),
        );
        let percent = u128::from(done.min(total)) * 100 / u128::from(total);
        format!("{percent}%")
    }
}
