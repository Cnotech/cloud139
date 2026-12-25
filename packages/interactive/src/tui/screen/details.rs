use super::super::app::Content;
use super::{
    FG, GOLD, GRAY, STRONG, Screen, bytes, datetime, files::icon, form::tail, safe, size, status,
    width,
};
use crate::protocol::{Item, Operation, Rule, Status, Task};
use ratatui::layout::Rect;

pub(super) const HELP: &[(&str, &str)] = &[
    ("↑ ↓ / PgUp PgDn", "移动光标或翻屏"),
    ("← / → / 1–5", "打开导航、聚焦内容、切换页面"),
    ("Enter / 双击", "进入目录或打开文件操作"),
    ("上一级 / 退格", "返回上级目录或上一视图"),
    ("Space / a", "勾选文件或批量操作"),
    ("End → Enter", "到末尾并加载更多"),
    ("/  F5  F10", "搜索、刷新、更多"),
    ("e / l / i", "输入路径、定位、详情"),
    ("F2 / m / c", "重命名、移动、复制"),
    ("u / d / Del", "上传、下载、移入回收站"),
    ("f / Space / p", "筛选传输、暂停单项或全部"),
    ("r / Del / g", "回收站还原、永久删除、刷新"),
    ("Tab / ← →", "聚焦操作栏或切换操作"),
    ("Esc / q / Ctrl+C", "返回、退出或中断当前客户端"),
    ("Tab / Enter / y", "切换操作、执行选中项、确认"),
    ("Esc / F9", "关闭弹窗、提交标有 F9 的操作"),
];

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
    ) {
        match content {
            Content::Help => {
                for (i, &(key, description)) in HELP.iter().take(area.height.into()).enumerate() {
                    let y = area.y + i as u16;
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
        self.subject(area, &item, direction);
        let meter = Rect::new(area.x, area.y + 3, area.width, 1);
        if let Some(total) = task.total.filter(|n| *n > 0 || task.status == Status::Done) {
            self.progress(meter, task.bytes, total, task.status);
        } else if matches!(task.op, Operation::Upload | Operation::Download) {
            self.text(meter, &format!("已传输 {}", bytes(task.bytes)), GRAY);
        }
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
