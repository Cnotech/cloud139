use super::{
    App, FG, GOLD, GRAY, Hit, STRONG, Screen, Status, UNITS, amount, bytes, clipped, status,
    unit_for, width,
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
        let scope = if app.transfer_scope.is_some() {
            " · 当前批次"
        } else if app.rule_scope.is_some() {
            " · 规则轮次"
        } else {
            ""
        };
        let mut label = format!("筛选：{}{scope}", app.filter.label());
        if app.totals.more || app.totals.page > 0 {
            label.push_str(&format!(
                " · 第 {} 页  [ 上页  ] 下页",
                u64::from(app.totals.page) + 1
            ));
        }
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
        let count = app.filtered_tasks().count();
        app.transfer.fit(count, usize::from(area.height));
        if count == 0 {
            self.text(Rect::new(x, area.y + 3, right - x, 1), "暂无传输任务", GRAY);
            return;
        }
        let tasks: Vec<_> = app.filtered_tasks().collect();
        let dense = area.height < 25;
        let step = if dense { 1 } else { 2 };
        let spacing = if area.height >= 30 { 4 } else { 3 };
        // 顶部滚出分组后仍显示分组标题，按实际占用行数保证当前项可见。
        let layout = |start: usize| {
            let mut rows = Vec::new();
            let mut previous = None;
            let mut y = area.y + 2;
            for (index, task) in tasks.iter().enumerate().skip(start) {
                let header = if previous != Some(task.status) {
                    if previous.is_some() && !dense {
                        y += 1;
                    }
                    y += step;
                    Some(y - step)
                } else {
                    None
                };
                let compact = matches!(task.status, Status::Done | Status::Cancelled);
                let height = if compact { 1 } else { 2 };
                if y + height > bottom {
                    break;
                }
                rows.push((index, header, y, height));
                y += if compact { step } else { spacing };
                previous = Some(task.status);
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
                let total = tasks.iter().filter(|t| t.status == task.status).count();
                let group = if task.status == Status::Done {
                    "历史 · 已完成"
                } else {
                    status(task.status)
                };
                self.group(area, line, &format!("{group}  {total}"), "");
            }
            let row = Rect::new(x - 1, y, area.width - 4, height);
            self.entry(
                row,
                index,
                !app.nav && app.tools.is_none() && index == app.transfer.index,
            );
            let direction = match task.op {
                Operation::Upload => "↑",
                Operation::Download => "↓",
                _ => "·",
            };
            self.text(Rect::new(x, y, 1, 1), direction, GRAY);
            let mut end = right;
            let rate = app.rates.speed(task).filter(|r| *r > 0);
            let paused = task.status == Status::Paused;
            if matches!(
                task.status,
                Status::Waiting | Status::Running | Status::Paused
            ) {
                let action = if paused { "▷ 继续" } else { "Ⅱ 暂停" };
                end -= width(action);
                let rect = Rect::new(end, y, width(action), 1);
                self.text(rect, action, FG);
                self.hit(rect, Hit::Pause(index));
                end -= 3;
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
            self.text(Rect::new(x + 3, y, end - x - 3, 1), &task.name, color);
            if height > 1 {
                let line = Rect::new(x + 3, y + 1, right - x - 3, 1);
                if let Some(total) = task.total.filter(|n| *n > 0) {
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

    pub(super) fn progress(&mut self, area: Rect, done: u64, total: u64, status: Status) {
        let paused = status == Status::Paused;
        let complete = status == Status::Done;
        let unit = unit_for(total);
        let amount = if complete {
            bytes(total)
        } else {
            format!(
                "{} / {} {}",
                amount(done, unit),
                amount(total, unit),
                UNITS[unit]
            )
        };
        let label = width(&amount).clamp(14, area.width - 14);
        let cells = area.width - label - 10;
        // 只有已确认完成的任务可以显示零字节的满进度条。
        let (done, total) = if complete { (1, 1) } else { (done, total) };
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
        self.right(
            area.right() - label - 2,
            area.y,
            &format!("{percent}%"),
            ink,
        );
        self.right(area.right(), area.y, &amount, GRAY);
    }
}
