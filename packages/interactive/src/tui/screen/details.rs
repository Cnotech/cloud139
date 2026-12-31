use super::super::app::Content;
use super::{
    FG, GOLD, GRAY, STRONG, Screen, bytes, datetime, files::icon, form::tail, safe, size, status,
    width,
};
use crate::protocol::{Item, Operation, Rule, Status, Task};
use crate::tui::version::{CURRENT, ServerVersion, Update};
use ratatui::layout::Rect;

pub(super) fn parent(item: &Item) -> &str {
    cloud139::display_path(super::super::app::service_parent(&item.path).unwrap_or("/"))
}

impl Screen<'_, '_> {
    pub(super) fn subject(&mut self, area: Rect, item: &Item, sub: &str) {
        let offset = if self.emoji {
            self.text(Rect::new(area.x, area.y, 2, 1), icon(item), FG);
            3
        } else {
            0
        };
        self.text(
            Rect::new(area.x + offset, area.y, area.width - offset, 1),
            &item.name,
            STRONG,
        );
        self.text(Rect::new(area.x, area.y + 1, area.width, 1), sub, GRAY);
    }

    pub(super) fn path(&mut self, line: Rect, path: &str, ink: ratatui::style::Color) {
        self.tail_text(line, cloud139::display_path(path), ink);
    }

    pub(super) fn tail_text(&mut self, line: Rect, value: &str, ink: ratatui::style::Color) {
        let path = safe(value);
        if width(&path) > line.width {
            self.text(
                line,
                &format!("…{}", tail(&path, line.width.saturating_sub(1))),
                ink,
            );
        } else {
            self.text(line, &path, ink);
        }
    }

    pub(super) fn info(&mut self, area: Rect, offset: u16, label: &str, value: &str) {
        if offset >= area.height {
            return;
        }
        let y = area.y + offset;
        self.text(Rect::new(area.x, y, 14, 1), label, GRAY);
        self.path(Rect::new(area.x + 16, y, area.width - 16, 1), value, FG);
    }

    pub(super) fn detail(
        &mut self,
        area: Rect,
        content: &Content,
        speed: Option<u64>,
        local: bool,
        server: Option<&ServerVersion>,
        update: &Update,
    ) {
        match content {
            Content::Version => {
                self.info(area, 0, "客户端版本", CURRENT);
                self.info(
                    area,
                    1,
                    "服务端版本",
                    server.map_or("—", |v| v.display.as_str()),
                );
                let line = |offset| Rect::new(area.x, area.y + offset, area.width, 1);
                let mismatch = server.and_then(ServerVersion::advice);
                if let Some((warning, advice)) = mismatch {
                    self.text(line(4), warning, GOLD);
                    self.text(line(5), advice, FG);
                }
                match update {
                    Update::Checking => self.text(line(2), "正在检查更新…", GRAY),
                    Update::Known { display, order } => {
                        self.info(area, 2, "最新版本", display);
                        if order.is_gt() {
                            if mismatch.is_some() {
                                self.text(line(3), "↑ 有新版本可用", GOLD);
                            } else {
                                self.text(line(4), "↑ 有新版本可用", GOLD);
                                if server.is_some() {
                                    self.text(line(5), "建议升级客户端和服务端", FG);
                                }
                            }
                        } else if order.is_eq() && server.is_some_and(ServerVersion::matches_client)
                        {
                            self.text(line(4), "当前已是最新版本", super::GREEN);
                        }
                    }
                    Update::Unavailable => {}
                }
            }
            Content::Help(rows) => {
                let stride = 1 + self.row_gap;
                let capacity = area.height.div_ceil(stride) as usize;
                for (i, &(key, description)) in rows.iter().take(capacity).enumerate() {
                    let y = area.y + i as u16 * stride;
                    self.text(Rect::new(area.x, y, 18, 1), key, STRONG);
                    self.text(
                        Rect::new(area.x + 19, y, area.width - 19, 1),
                        description,
                        GRAY,
                    );
                }
            }
            Content::File { item, trash } => {
                if *trash {
                    self.subject(area, item, "");
                    let days = item
                        .remaining_days
                        .map(|n| format!("剩余 {n} 天"))
                        .unwrap_or_else(|| "剩余时间未知".into());
                    self.text(
                        Rect::new(area.x, area.y + 1, area.width, 1),
                        &format!("{days}，到期后永久删除。"),
                        GOLD,
                    );
                    self.info(area, 3, "大小", &size(item));
                    self.info(
                        area,
                        5,
                        "删除时间",
                        &format!("{} (UTC+8)", datetime(item.modified)),
                    );
                    if item.dir {
                        self.text(
                            Rect::new(area.x, area.y + 7, area.width, 1),
                            "还原或永久删除将包含目录中的全部内容。",
                            GRAY,
                        );
                    }
                } else {
                    self.subject(area, item, "");
                    self.info(area, 1, "云端路径", &item.path);
                    self.info(area, 3, "文件大小", &size(item));
                    self.info(
                        area,
                        5,
                        "修改时间",
                        &format!("{} (UTC+8)", datetime(item.modified)),
                    );
                    if item.id.is_empty() {
                        self.text(
                            Rect::new(area.x, area.y + 7, area.width, 1),
                            "云端未提供唯一标识，此条目无法提交操作。",
                            GOLD,
                        );
                    }
                }
            }
            Content::Task(task) => self.task_detail(area, task, speed, local),
            Content::Rule(rule) => self.rule_detail(area, rule, local, false),
            Content::Log(rule) => self.rule_detail(area, rule, local, true),
            Content::Message(_) | Content::Exit(_) => {}
        }
    }

    fn task_detail(&mut self, area: Rect, task: &Task, speed: Option<u64>, local: bool) {
        let direction = match task.op {
            Operation::Upload => "上传到个人云",
            Operation::Download if !local => "下载到服务主机",
            Operation::Download => "下载到本地",
            Operation::SaveShare => "转存",
            Operation::Copy => "复制",
            Operation::Move => "移动",
            Operation::Rename => "重命名",
            Operation::Mkdir => "新建目录",
            Operation::Remove => "移入回收站",
            Operation::Restore => "还原",
            Operation::Purge => "永久删除",
            Operation::Sync(_) => "同步",
        };
        let item = Item {
            name: task.name.clone(),
            dir: task.op == Operation::Mkdir,
            ..Item::default()
        };
        let mut header = area;
        if let Some(total) = task.total {
            let size = bytes(total);
            header.width -= width(&size) + 2;
            self.right(area.right(), area.y, &size, GRAY);

            let meter = Rect::new(area.x, area.y + 3, area.width, 1);
            let percent = self.progress_bar(meter, task.bytes, total, task.status);
            let progress = match task.status {
                Status::Done | Status::Waiting => percent,
                _ => format!("已传输 {} · {percent}", bytes(task.bytes)),
            };
            let ink = if task.status == Status::Paused {
                GRAY
            } else {
                FG
            };
            self.right(area.right(), area.y + 1, &progress, ink);
        } else if matches!(task.op, Operation::Upload | Operation::Download) {
            let progress = format!("已传输 {}", bytes(task.bytes));
            self.right(area.right(), area.y + 1, &progress, GRAY);
        }
        self.subject(header, &item, direction);
        let target = if task.target.is_empty() {
            "实际落点尚未确认"
        } else {
            &task.target
        };
        let state = if task.evidence.blocked {
            "依赖受阻"
        } else if task.status == Status::Unknown {
            "结果尚未确认"
        } else {
            status(task.status)
        };
        if matches!(task.status, Status::Done | Status::Running | Status::Paused) {
            let directory = match task.op {
                Operation::Download => super::super::app::service_parent(&task.target),
                Operation::Upload if task.total.is_some() => task
                    .target
                    .rsplit_once('/')
                    .map(|(dir, _)| if dir.is_empty() { "/" } else { dir }),
                _ => None,
            };
            if let Some(dir) = directory {
                self.info(area, 5, "目标目录", dir);
            } else {
                self.info(area, 5, "目标", target);
            }
        } else {
            self.info(area, 5, "目标：", target);
        }
        let active = task.status == Status::Running
            && matches!(task.op, Operation::Upload | Operation::Download);
        self.info(area, 7, "当前状态", if active { "传输中" } else { state });
        if active {
            let speed = speed.filter(|n| *n > 0);
            let rate = speed
                .map(|n| format!("{}/s", bytes(n)))
                .unwrap_or_else(|| "计算中…".into());
            self.info(area, 9, "来源", &task.source);
            let mut rate = rate;
            if let Some(total) = task.total.filter(|n| *n > 0) {
                let eta = speed
                    .map(|n| {
                        let s = total.saturating_sub(task.bytes).div_ceil(n);
                        format!("{:02}:{:02}", s / 60, s % 60)
                    })
                    .unwrap_or_else(|| "—".into());
                rate.push_str(&format!(" · 剩余 {eta}"));
            }
            self.info(area, 10, "传输速度", &rate);
        } else if matches!(task.status, Status::Paused | Status::Done) {
            self.info(area, 9, "来源", &task.source);
        } else {
            if task.status == Status::Unknown
                && task.detail == crate::store::InvalidRecord::EVIDENCE.0
            {
                self.info(area, 8, "来源：", &task.source);
                self.info(area, 9, "说明", &task.detail);
                self.text(
                    Rect::new(area.x, area.y + 10, area.width, 1),
                    &self.evidence_hint(local),
                    GOLD,
                );
            } else {
                self.info(area, 9, "来源：", &task.source);
                self.info(area, 10, "说明", &task.detail);
            }
        }
    }

    pub(super) fn rule_title(&mut self, area: Rect, rule: &Rule) {
        let (state, color) = if rule.paused {
            ("○ 已暂停", GOLD)
        } else {
            ("● 运行中", super::GREEN)
        };
        self.right(area.right(), area.y, state, color);
        let sub = format!(" · {}", interval(rule.spec.interval_minutes));
        let room = area.width.saturating_sub(width(state) + width(&sub) + 2);
        let name = super::clipped(&safe(&rule.spec.name), room.into());
        self.text(Rect::new(area.x, area.y, room, 1), &name, STRONG);
        self.text(
            Rect::new(area.x + width(&name), area.y, width(&sub), 1),
            &sub,
            GRAY,
        );
    }

    fn rule_detail(&mut self, area: Rect, rule: &Rule, local: bool, log: bool) {
        self.rule_title(area, rule);
        let mut y = 2;
        if !log {
            let host = if local { "本地" } else { "服务主机" };
            let direction = if rule.spec.upload {
                format!("{host} → 个人云")
            } else {
                format!("个人云 → {host}")
            };
            self.text(
                Rect::new(area.x, area.y + 1, area.width, 1),
                &format!(
                    "{direction}   ·   文件稳定期 {}",
                    stability(rule.spec.stable_for)
                ),
                GRAY,
            );
            self.info(
                area,
                3,
                if local {
                    "本地目录"
                } else {
                    "服务主机目录"
                },
                &rule.spec.local,
            );
            self.info(area, 5, "云端目录", &format!("cloud:{}", rule.spec.cloud));
            self.info(area, 7, "排除规则", &exclusions(&rule.spec.excludes));
            y = 9;
        }
        let now = chrono::Utc::now().timestamp();
        for (label, time, empty) in [
            ("上次执行", rule.last_attempt, "尚未执行"),
            ("最近成功", rule.last_success, "尚无成功记录"),
            (
                "下次执行",
                (!rule.paused).then_some(rule.next_run),
                "已暂停",
            ),
        ] {
            if !log && label == "最近成功" {
                continue;
            }
            let Some(t) = time else {
                self.info(area, y, label, empty);
                y += 2;
                continue;
            };
            let relative = relative_time(now, t, label == "下次执行");
            self.info(area, y, label, &relative);
            let stamp = format!("（{}）", datetime(time));
            let wrap = 16 + width(&relative) + width(&stamp) > area.width;
            let x = area.x + 16 + if wrap { 0 } else { width(&relative) };
            self.text(
                Rect::new(x, area.y + y + u16::from(wrap), area.right() - x, 1),
                &stamp,
                GRAY,
            );
            y += 2;
        }
        if log {
            self.divider(area, area.y + y - 1);
            if let Some(error) = &rule.last_error {
                for line in super::files::wrapped(&safe(error), area.width)
                    .into_iter()
                    .take(2)
                {
                    self.text(
                        Rect::new(area.x, area.y + y, area.width, 1),
                        line,
                        super::RED,
                    );
                    y += 1;
                }
            }
            let total = rule.delayed.iter().sum::<usize>();
            if total > 0 {
                let reasons = ["占用", "等待稳定", "写入变化"]
                    .into_iter()
                    .zip(rule.delayed)
                    .filter(|(_, n)| *n > 0)
                    .map(|(s, n)| format!("{s} {n}"))
                    .collect::<Vec<_>>()
                    .join(" · ");
                self.text(
                    Rect::new(area.x, area.y + y, area.width, 1),
                    &format!("暂缓 {total} 项   {reasons}"),
                    GOLD,
                );
                y += 1;
                if let Some(at) = rule.stable_at {
                    let remaining = (at - now).max(0);
                    let hint = if remaining > 0 {
                        format!("最早还需稳定 {remaining} 秒")
                    } else {
                        "稳定期已到，等待复查".into()
                    };
                    self.text(Rect::new(area.x, area.y + y, area.width, 1), &hint, GRAY);
                    y += 1;
                }
            }
            let label = if rule.issues > 0 {
                format!("⚠ {} 项待处理", rule.issues)
            } else if rule.last_error.is_none() {
                "暂无待处理项".into()
            } else {
                return;
            };
            self.text(
                Rect::new(area.x, area.y + y, area.width, 1),
                &label,
                if rule.issues > 0 { GOLD } else { GRAY },
            );
            let stats = ["同步冲突", "传输失败", "结果未确认", "依赖受阻", "持续暂缓"]
                .into_iter()
                .zip(rule.breakdown)
                .filter(|(_, count)| *count > 0)
                .map(|(key, count)| format!("{key} {count}"))
                .collect::<Vec<_>>();
            for (i, chunk) in stats.chunks(2).enumerate() {
                self.text(
                    Rect::new(area.x, area.y + y + 1 + i as u16, area.width, 1),
                    &chunk.join("   "),
                    FG,
                );
            }
        }
    }
}
pub(super) fn stability(seconds: u32) -> String {
    match seconds {
        0 => "关闭".into(),
        120 | 300 | 600 => format!("{} 分钟", seconds / 60),
        _ => format!("{seconds} 秒"),
    }
}
pub(super) fn interval(minutes: u32) -> String {
    if minutes.is_multiple_of(1440) {
        format!("每 {} 天", minutes / 1440)
    } else if minutes.is_multiple_of(60) {
        format!("每 {} 小时", minutes / 60)
    } else {
        format!("每 {minutes} 分钟")
    }
}
pub(super) fn exclusions(items: &[String]) -> String {
    if items.is_empty() {
        return "无".into();
    }
    items
        .iter()
        .map(|s| match s.as_str() {
            crate::sync::MAC => "macOS 系统文件",
            crate::sync::WINDOWS => "Windows 系统文件",
            other => other,
        })
        .collect::<Vec<_>>()
        .join("、")
}
fn relative_time(now: i64, time: i64, next: bool) -> String {
    if next && time <= now {
        return "等待执行".into();
    }
    let seconds = now.abs_diff(time);
    if seconds < 5 && time <= now {
        return "刚刚".into();
    }
    let (value, unit) = match seconds {
        0..60 => (seconds, "秒"),
        60..3600 => (seconds / 60, "分钟"),
        3600..86400 => (seconds / 3600, "小时"),
        _ => (seconds / 86400, "天"),
    };
    format!("{value} {unit}{}", if time > now { "后" } else { "前" })
}
