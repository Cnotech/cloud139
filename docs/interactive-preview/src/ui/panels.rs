use super::*;
use crate::app::PARALLEL_TASKS;

impl Screen<'_, '_> {
    pub(super) fn extra(&mut self, a: &App, r: Rect) {
        self.border(r, "", EDGE);
        let x = r.x + 2;
        let title = format!(" {} ", PAGES[a.page]);
        self.text(x, r.y, width(&title), &title, STRONG);
        let count = match a.page {
            1 => Some(format!("{} 项", a.jobs.len())),
            2 => Some(format!("{} 条规则", a.rules.len())),
            3 => Some(format!("{} 项", a.drive.trash.len())),
            _ => None,
        };
        if let Some(count) = count {
            self.text(x + width(&title), r.y, 20, &format!("· {count} "), GRAY);
        }
        match a.page {
            1 => self.transfers(a, r),
            2 => self.sync(a, r),
            3 => self.trash(a, r),
            _ => self.settings(a, r),
        }
        if !a.message.is_empty() {
            self.text(
                x + 1,
                r.bottom() - 2,
                r.width - 20,
                &format!("{:<30}", a.message),
                FG,
            );
        }
    }

    fn group(&mut self, r: Rect, y: u16, name: &str, color: Color, action: &str) {
        let x = r.x + 3;
        let end = r.right() - 3;
        self.text(x, y, width(name), name, color);
        let start = x + width(name) + 2;
        let finish = end.saturating_sub(if action.is_empty() {
            0
        } else {
            width(action) + 2
        });
        let len = finish.saturating_sub(start);
        self.text(start, y, len, &"─".repeat(len.into()), SOFT);
        self.right(end, y, action, GRAY);
    }

    fn entry(&mut self, a: &App, r: Rect, index: usize, y: u16, lines: u16) {
        let area = Rect::new(r.x + 2, y, r.width - 4, lines);
        if index == a.cursor && a.zone == Zone::Main {
            for line in y..y + lines {
                self.highlight(area.x, line, area.width);
            }
        }
        self.hits.push((area, Target::Row(index)));
    }

    pub(super) fn meter(&mut self, x: u16, y: u16, w: u16, job: &Job) {
        let amount = if job.progress == 1000 {
            job.size.clone()
        } else {
            format!("{} / {}", job.transferred, job.size)
        };
        let end = x + w;
        let label = width(&amount).clamp(14, 19);
        let cells = w - label - 10;
        let value = job.progress.min(1000);
        self.progress_bar(x, y, cells, value, job.paused);
        let ink = if job.paused { GRAY } else { FG };
        self.right(end - label - 2, y, &format!("{}%", value / 10), ink);
        self.right(end, y, &amount, GRAY);
    }

    fn progress_bar(&mut self, x: u16, y: u16, cells: u16, value: u16, paused: bool) {
        let filled = match value {
            0 => 0,
            1000 => cells,
            _ => ((u32::from(cells) * u32::from(value) + 500) / 1000) as u16,
        };
        let tip = u16::from(value > 0 && value < 1000);
        let used = filled.clamp(tip, cells - tip);
        let ink = if paused { GRAY } else { FG };
        self.text(x, y, 1, "[", GRAY);
        self.text(x + 1, y, used - tip, &"=".repeat((used - tip).into()), ink);
        if tip == 1 {
            self.text(x + used, y, 1, ">", if paused { GRAY } else { STRONG });
        }
        self.text(
            x + 1 + used,
            y,
            cells - used,
            &"-".repeat((cells - used).into()),
            Color::Rgb(101, 101, 101),
        );
        self.text(x + 1 + cells, y, 1, "]", GRAY);
    }

    fn transfers(&mut self, a: &App, r: Rect) {
        let right = r.right() - 3;
        let x = r.x + 3;
        self.top_tools(a, r);
        self.text(
            x,
            r.bottom() - 2,
            right - x,
            &format!("{PARALLEL_TASKS} {}", a.limit),
            GRAY,
        );
        if a.jobs.is_empty() {
            self.text(x, r.y + 3, 20, "暂无传输任务", GRAY);
            return;
        }
        let order = a.job_order();
        let tall = r.height >= 30;
        let dense = r.height < 25;
        let spacing = if tall { 4 } else { 3 };
        let step = if dense { 1 } else { 2 };
        let room = usize::from(r.height - 4);
        // 按分组、标题和实际行高排版，列表滚动后仍显示首项所在组的标题。
        let layout = |start: usize| {
            let mut lines = Vec::new();
            let mut y = 0usize;
            let mut previous = "";
            for (pos, &index) in order.iter().enumerate().skip(start) {
                let job = &a.jobs[index];
                let section = job.group();
                let header = if previous != section {
                    if !previous.is_empty() && !dense {
                        y += 1;
                    }
                    let title = y;
                    y += step;
                    Some(title)
                } else {
                    None
                };
                let done = job.progress == 1000;
                if y + if done { 1 } else { 2 } > room {
                    break;
                }
                lines.push((pos, index, header, y));
                y += if done { step } else { spacing };
                previous = section;
            }
            lines
        };
        let mut start = a.cursor.saturating_sub(room);
        let mut rows = layout(start);
        while start < a.cursor && rows.last().is_none_or(|row| row.0 < a.cursor) {
            start += 1;
            rows = layout(start);
        }
        let base = r.y + 2;
        for (pos, index, header, offset) in rows {
            let job = &a.jobs[index];
            let done = job.progress == 1000;
            if let Some(line) = header {
                let total = a
                    .jobs
                    .iter()
                    .filter(|other| other.group() == job.group())
                    .count();
                let y = base + line as u16;
                self.group(r, y, &format!("{}  {total}", job.group()), GRAY, "");
            }
            let y = base + offset as u16;
            self.entry(a, r, pos, y, if done { 1 } else { 2 });
            let dir = if job.upload { "↑" } else { "↓" };
            self.text(x, y, 1, dir, GRAY);
            if done {
                self.text(x + 3, y, right - x - 24, &job.name, FG);
                self.right(right - 9, y, &job.size, GRAY);
                self.right(right, y, job.time, GRAY);
                continue;
            }
            let state = if job.paused {
                "▷ 继续"
            } else {
                "Ⅱ 暂停"
            };
            let mut stop = right - width(state);
            self.button(stop, y, state, FG, Target::Pause(index));
            if !job.paused {
                let stats = format!("{}   剩余 {}", job.speed, job.time);
                stop -= width(&stats) + 3;
                self.text(stop, y, width(&stats), &stats, GRAY);
            }
            self.text(x + 3, y, stop - x - 5, &job.name, FG);
            self.meter(x + 3, y + 1, right - x - 3, job);
        }
    }

    fn sync(&mut self, a: &App, r: Rect) {
        let x = r.x + 3;
        let right = r.right() - 3;
        self.button(right - 12, r.y, " r 立即扫描 ", FG, Target::Key(Char('r')));
        let mut y = r.y + 2;
        let gap = if r.height >= 25 { 4 } else { 3 };
        if a.conflict {
            self.group(r, y, "待处理  1", GOLD, "");
            y += 2;
            self.entry(a, r, 0, y, 1);
            self.text(x, y, 1, "!", GOLD);
            if a.emoji {
                self.text(x + 3, y, 2, "📊", FG);
            }
            self.text(x + if a.emoji { 7 } else { 3 }, y, 24, "预算表.xlsx", FG);
            self.right(right - 14, y, "两端均已修改", GRAY);
            self.right(right, y, "处理冲突 ›", GOLD);
            y += gap - 1;
        }
        let enabled = a.rules.iter().filter(|rule| rule.enabled).count();
        self.group(r, y, "同步规则", GRAY, &format!("{enabled} 条已启用"));
        y += 2;
        for (i, rule) in a.rules.iter().enumerate() {
            let pos = i + usize::from(a.conflict);
            self.entry(a, r, pos, y, 2);
            if a.cursor == pos && a.zone == Zone::Main {
                self.text(x, y, 1, "›", STRONG);
            }
            self.text(x + 3, y, 12, rule.name, STRONG);
            self.text(x + 3 + width(rule.name) + 3, y, 20, rule.interval, GRAY);
            self.text(
                x + 3,
                y + 1,
                right - x - 3,
                &format!("{}  →  {}", rule.source, rule.dest),
                GRAY,
            );
            let (label, color) = if rule.enabled {
                ("已启用", FG)
            } else {
                ("已暂停", GRAY)
            };
            self.button(right - width(label), y, label, color, Target::ToggleRule(i));
            y += gap;
        }
        self.text(x, r.bottom() - 2, 28, "上次扫描 14:30", GRAY);
    }

    fn trash(&mut self, a: &App, r: Rect) {
        let x = r.x + 3;
        let right = r.right() - 3;
        let y = r.y + 2;
        self.top_tools(a, r);
        if a.drive.trash.is_empty() {
            self.text(x, y + 1, 30, "回收站为空", GRAY);
            return;
        }
        let selected = a.drive.trash.iter().filter(|e| e.checked).count();
        self.text(
            x + 6,
            y,
            18,
            &if selected == 0 {
                "名称".into()
            } else {
                format!("已选 {selected} 项")
            },
            GRAY,
        );
        for (off, label) in [(32, "大小"), (12, "删除时间"), (0, "剩余")] {
            self.right(right - off, y, label, GRAY);
        }
        let stride = if r.height < 23 { 1 } else { 2 };
        let visible = usize::from((r.height - 13).div_ceil(stride));
        let top = (a.cursor + 1).saturating_sub(visible);
        for (idx, entry) in a.drive.trash.iter().enumerate().skip(top).take(visible) {
            let item = &entry.item;
            let row = y + 2 + (idx - top) as u16 * stride;
            self.entry(a, r, idx, row, 1);
            if idx == a.cursor && a.zone == Zone::Main {
                self.text(x, row, 1, "›", STRONG);
            }
            self.button(
                x + 2,
                row,
                if entry.checked { "[x]" } else { "[ ]" },
                if entry.checked { STRONG } else { GRAY },
                Target::Check(idx),
            );
            if a.emoji {
                self.text(x + 6, row, 2, item.icon(), FG);
            }
            let start = x + if a.emoji { 9 } else { 6 };
            let name = format!("{}{}", item.name(), if item.folder() { "/" } else { "" });
            self.text(start, row, right - start - 43, &name, FG);
            let (time, days) = (entry.deleted, entry.days);
            self.right(right - 32, row, &item.size, GRAY);
            self.right(right - 12, row, time, GRAY);
            self.right(
                right,
                row,
                &format!("{days} 天"),
                if days < 3 { GOLD } else { GRAY },
            );
        }
        let bottom = r.bottom() - 2;
        if let Some(entry) = a.drive.trash.get(a.cursor) {
            let item = &entry.item;
            self.rule(r, bottom - 7);
            self.text(x, bottom - 6, r.width - 6, item.name(), STRONG);
            self.text(
                x,
                bottom - 4,
                r.width - 6,
                &format!(
                    "原位置      {}",
                    if item.parent().is_empty() {
                        "/"
                    } else {
                        item.parent()
                    }
                ),
                GRAY,
            );
            self.text(
                x,
                bottom - 2,
                r.width - 6,
                &format!("删除时间    {}", entry.deleted),
                GRAY,
            );
        }
        if a.message.is_empty() {
            self.text(
                x,
                bottom,
                r.width - 6,
                if selected == 0 {
                    "到期后永久删除"
                } else {
                    "操作将应用于勾选项    Esc 取消勾选"
                },
                GRAY,
            );
        }
        self.right(right, bottom, "Space 勾选   Enter 详情", GRAY);
    }

    fn settings(&mut self, a: &App, r: Rect) {
        let toggle = |on| if on { "[x] 开启" } else { "[ ] 关闭" }.to_string();
        let settings = [
            (PARALLEL_TASKS, format!("{} 个  ›", a.limit)),
            ("下载目录", format!("{}  ›", a.download_dir)),
            ("文件和导航图标", toggle(a.emoji)),
            ("警告与冲突颜色", toggle(a.alerts)),
            ("重置模拟数据", "›".into()),
            ("离开界面", "›".into()),
        ];
        let stride = if r.height >= 25 { 2 } else { 1 };
        let x = r.x + 3;
        let mut y = r.y + 2;
        for (i, (name, value)) in settings.iter().enumerate() {
            if i % 2 == 0 {
                self.group(r, y, ["传输", "界面", "会话"][i / 2], GRAY, "");
                y += 2;
            }
            self.entry(a, r, i, y, 1);
            if a.cursor == i && a.zone == Zone::Main {
                self.text(x, y, 1, "›", STRONG);
            }
            self.text(x + 3, y, 20, name, FG);
            let w = width(value).min(r.width - 30);
            self.text(
                r.right() - 3 - w,
                y,
                w,
                value,
                if value.starts_with("[ ]") { GRAY } else { FG },
            );
            y += stride + u16::from(i % 2 == 1);
        }
        self.text(x, r.bottom() - 2, 32, "仅在本次运行生效", GRAY);
    }
}
