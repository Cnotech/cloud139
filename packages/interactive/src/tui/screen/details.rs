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

    fn info(&mut self, area: Rect, offset: u16, label: &str, value: &str) {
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
    ) {
        match content {
            Content::Version(update) => {
                self.info(area, 0, "客户端版本", CURRENT);
                self.info(
                    area,
                    1,
                    "服务端版本",
                    server.map_or("—", |v| v.display.as_str()),
                );
                if let Some((warning, advice)) = server.and_then(ServerVersion::advice) {
                    self.text(Rect::new(area.x, area.y + 4, area.width, 1), warning, GOLD);
                    self.text(Rect::new(area.x, area.y + 5, area.width, 1), advice, FG);
                }
                match update {
                    Update::Checking(_) => {
                        self.text(
                            Rect::new(area.x, area.y + 2, area.width, 1),
                            "正在检查更新…",
                            GRAY,
                        );
                    }
                    Update::Finished(Some(version)) => {
                        let latest = format!("v{version}");
                        self.info(area, 2, "最新版本", &latest);
                        if latest == CURRENT && server.is_some_and(ServerVersion::matches_client) {
                            self.text(
                                Rect::new(area.x, area.y + 4, area.width, 1),
                                "当前已是最新版本",
                                super::GREEN,
                            );
                        }
                    }
                    Update::Finished(None) => {}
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
            Content::Rule(rule) => self.rule_detail(area, rule, local),
            Content::Message(_) => {}
        }
    }

    fn task_detail(&mut self, area: Rect, task: &Task, speed: Option<u64>, local: bool) {
        let direction = match task.op {
            Operation::Upload => "上传到个人云",
            Operation::Download if !local => "下载到服务主机",
            Operation::Download => "下载到本地",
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
        let state = if task.status == Status::Unknown {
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
            self.info(area, 11, "传输速度", &rate);
        } else if matches!(task.status, Status::Paused | Status::Done) {
            self.info(area, 9, "来源", &task.source);
        } else {
            self.info(area, 9, "来源：", &task.source);
            self.info(area, 11, "说明", &task.detail);
        }
    }

    fn rule_detail(&mut self, area: Rect, rule: &Rule, local: bool) {
        self.text(area, &rule.spec.name, STRONG);
        let direction = match (local, rule.spec.upload) {
            (true, true) => "本地 → 个人云",
            (true, false) => "个人云 → 本地",
            (false, true) => "服务主机 → 个人云",
            (false, false) => "个人云 → 服务主机",
        };
        self.text(
            Rect::new(area.x, area.y + 1, area.width, 1),
            direction,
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
        self.info(
            area,
            7,
            "运行间隔",
            &format!("每 {} 分钟", rule.spec.interval_minutes),
        );
        self.info(area, 9, "上次执行", &datetime(rule.last_attempt));
        let state = if rule.paused {
            "已暂停"
        } else {
            "已启用"
        };
        if rule.issues > 0 {
            self.info(
                area,
                11,
                "状态",
                &format!("{state} · 未解决 {} 项", rule.issues),
            );
        } else {
            self.info(area, 11, "状态", state);
        }
    }
}
