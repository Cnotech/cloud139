use super::*;
use crate::{
    app::{Modal, PARALLEL_TASKS},
    model::Item,
};

fn is_confirmation(m: &Modal) -> bool {
    matches!(
        m.title,
        "离开界面" | "清除已完成记录" | "移除任务" | "重置模拟数据"
    )
}

pub(super) fn bounds(m: &Modal, area: Rect) -> Rect {
    let (w, h) = match m.title {
        "菜单" => (34, 13),
        "文件操作" | "更多操作" => (50, 7 + 2 * m.buttons.len() as u16),
        "处理同步冲突" => (68, 22),
        _ if m.directory.is_some() => (74, 24.min(area.height - 2)),
        "选择本地文件" => (74, 26.min(area.height - 2)),
        "确认上传" => (
            74,
            (14 + 2 * m.upload.as_ref().unwrap().review.len() as u16)
                .clamp(18, 26.min(area.height - 2)),
        ),
        "快捷键" => (60, 7 + m.lines.len() as u16),
        "手动输入路径" => (74, 13),
        "下载目录" => (74, 11),
        "任务详情" | "同步规则" | "回收站详情" => (62, 19),
        "查看详情" => (62, 15),
        _ if !m.trash_ids.is_empty() => (68, 16),
        _ if is_confirmation(m) => (52, 10),
        _ if !m.targets.is_empty() => (62, 14),
        _ => (58, 11),
    };
    Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h)
}

impl Screen<'_, '_> {
    pub(super) fn popup(&mut self, a: &App, r: Rect) {
        let Some(m) = &a.modal else { return };
        self.hits.clear();
        let menu = matches!(m.title, "文件操作" | "更多操作" | "菜单");
        let confirm = is_confirmation(m);
        let area = self.frame.area();
        let w = r.width;
        if !self.plain {
            self.frame
                .buffer_mut()
                .set_style(area, Style::default().fg(EDGE).bg(BG));
        }
        // 遮罩边界切到汉字或图标时，清掉跨界的另一半，避免终端跳过边框单元格。
        let buffer = self.frame.buffer_mut();
        for y in r.y..r.bottom() {
            for edge in [r.x, r.right()] {
                if width(buffer[(edge - 1, y)].symbol()) > 1 {
                    buffer[(edge - 1, y)].set_symbol(" ");
                    buffer[(edge, y)].set_symbol(" ");
                }
            }
        }
        self.frame.render_widget(Clear, r);
        if !self.plain {
            self.frame
                .buffer_mut()
                .set_style(r, Style::default().bg(Color::Rgb(32, 32, 32)));
        }
        self.border(r, "", Color::Rgb(137, 137, 137));
        let title = match m.title {
            "查看详情" => "文件详情",
            "↓ 下载到本地" => "下载到本地",
            "移动" => "移动到",
            "复制" => "复制到",
            _ if confirm => "请确认",
            s => s,
        };
        let x = r.x + 3;
        let y = r.y + 2;
        self.text(x - 1, r.y, w - 16, &format!(" {title} "), STRONG);
        let close = if menu { " Esc × " } else { " × " };
        self.button(
            r.right() - 2 - width(close),
            r.y,
            close,
            GRAY,
            Target::Key(KeyCode::Esc),
        );
        if menu {
            self.menu(a, m, r);
            return;
        }
        match m.title {
            _ if m.directory.is_some() => self.directory(a, m, r),
            "任务详情" => {
                if let Some(index) = a.current_job() {
                    let job = &a.jobs[index];
                    let file = Item::new(&job.name, &job.size);
                    self.subject(
                        a,
                        r,
                        &file,
                        if job.upload {
                            "上传到个人云"
                        } else {
                            "下载到本地"
                        },
                    );
                    self.meter(x, y + 3, w - 6, job);
                    self.info(r, y + 5, "目标目录", &job.dest);
                    self.info(
                        r,
                        y + 7,
                        "当前状态",
                        if job.active() {
                            "传输中"
                        } else {
                            job.group()
                        },
                    );
                    if job.active() {
                        self.info(r, y + 9, "传输速度", job.speed);
                        self.info(r, y + 11, "预计剩余", job.time);
                    }
                }
            }
            "同步规则" => {
                let rule = &a.rules[a.cursor - usize::from(a.conflict)];
                self.text(x, y, w - 6, rule.name, STRONG);
                self.text(x, y + 1, w - 6, "本地 → 个人云", GRAY);
                self.info(r, y + 3, "本地目录", rule.source);
                self.info(r, y + 5, "云端目录", rule.dest);
                self.info(r, y + 7, "运行间隔", rule.interval);
                self.info(r, y + 9, "上次执行", rule.last);
                self.info(
                    r,
                    y + 11,
                    "状态",
                    if rule.enabled {
                        "已启用"
                    } else {
                        "已暂停"
                    },
                );
            }
            "回收站详情" => {
                let entry = &a.drive.trash[a.cursor];
                let item = &entry.item;
                self.subject(a, r, item, item.parent());
                let (time, days) = (entry.deleted, entry.days);
                self.info(r, y + 3, "大小", &item.size);
                self.info(r, y + 5, "删除时间", time);
                self.info(r, y + 7, "剩余时间", &format!("{days} 天"));
                self.rule(r, y + 9);
                self.text(
                    x,
                    y + 11,
                    w - 6,
                    if item.folder() {
                        "还原或永久删除将包含目录中的全部内容。"
                    } else {
                        "到期后将永久删除，无法恢复。"
                    },
                    GRAY,
                );
            }
            _ if !m.trash_ids.is_empty() => {
                let count = m.targets.len();
                let restore = m.title == "还原";
                let summary = if m.title == "清空回收站" {
                    format!("将永久删除回收站中的全部 {count} 项")
                } else {
                    format!("将{} {count} 项", m.title)
                };
                self.text(x, y, w - 6, &summary, STRONG);
                for (i, item) in m.targets.iter().take(3).enumerate() {
                    let suffix = if item.folder() { "/" } else { "" };
                    self.text(
                        x,
                        y + 2 + i as u16,
                        w - 6,
                        &format!("{}{suffix}", item.path),
                        FG,
                    );
                }
                if count > 3 {
                    self.text(x, y + 5, w - 6, &format!("另有 {} 项", count - 3), GRAY);
                }
                let note = if restore {
                    "还原到原位置，遇到同名项时不会覆盖。"
                } else if m.targets.iter().any(Item::folder) {
                    "包含目录中的全部内容。永久删除后无法恢复。"
                } else {
                    "永久删除后无法恢复。"
                };
                self.text(x, y + 7, w - 6, note, if restore { GRAY } else { DANGER });
            }
            "查看详情" => {
                let item = &m.targets[0];
                self.subject(a, r, item, item.parent());
                self.info(r, y + 3, "文件大小", &item.size);
                self.info(r, y + 5, "修改时间", &format!("{} (UTC+8)", item.date));
                self.info(r, y + 7, "存储位置", "个人云");
            }
            "处理同步冲突" => self.conflict(a, r),
            "选择本地文件" | "确认上传" => self.upload(a, m, r),
            "快捷键" => {
                for (i, line) in m.lines.iter().enumerate() {
                    let row = y + i as u16;
                    if let Some((key, desc)) = line.split_once("  ") {
                        self.text(x, row, 18, key, STRONG);
                        self.text(x + 19, row, w - 25, desc.trim(), GRAY);
                    } else {
                        self.text(x, row, w - 6, line, GRAY);
                    }
                }
            }
            _ if confirm => {
                self.text(x, y, w - 6, &format!("{}？", m.title), STRONG);
                self.text(x, y + 2, w - 6, &m.lines[0], GRAY);
            }
            _ => {
                if !m.targets.is_empty() {
                    self.selection(a, m, r);
                }
                if let Some(input) = &m.input {
                    let label = match m.title {
                        "手动输入路径" => {
                            self.text(x, y, w - 6, &m.lines[0], STRONG);
                            "输入绝对路径或相对当前目录的路径"
                        }
                        "重命名" => "新名称",
                        "新建目录" => "目录名称",
                        PARALLEL_TASKS => &m.lines[0],
                        "下载目录" => "默认保存目录",
                        _ => "按名称搜索个人云",
                    };
                    let row = r.bottom() - 8;
                    self.text(x, row - 1, w - 6, label, GRAY);
                    self.highlight(x, row, w - 6);
                    let mut tail = input.as_str();
                    while width(tail) > w - 9 {
                        tail = &tail[tail.chars().next().unwrap().len_utf8()..];
                    }
                    self.text(x + 1, row, w - 8, tail, STRONG);
                    self.frame.set_cursor_position((x + 1 + width(tail), row));
                } else if m.title == "移入回收站" {
                    self.text(
                        x,
                        y + 4,
                        w - 6,
                        "移入后可在回收站还原，到期后永久删除。",
                        GRAY,
                    );
                }
            }
        }
        if !m.error.is_empty() {
            self.text(x, r.bottom() - 6, w - 6, &m.error, GOLD);
        }
        self.actions(a, m, r);
    }

    fn subject(&mut self, a: &App, r: Rect, item: &Item, sub: &str) {
        let x = r.x + 3;
        let y = r.y + 2;
        let offset = if a.emoji {
            self.text(x, y, 2, item.icon(), FG);
            3
        } else {
            0
        };
        self.text(x + offset, y, r.width - 6 - offset, item.name(), STRONG);
        self.text(
            x,
            y + 1,
            r.width - 6,
            if sub.is_empty() { "/" } else { sub },
            GRAY,
        );
    }
    fn selection(&mut self, a: &App, m: &Modal, r: Rect) {
        if let [item] = m.targets.as_slice() {
            let dir = if item.parent().is_empty() {
                "/"
            } else {
                item.parent()
            };
            let sub = if matches!(m.title, "文件操作" | "更多操作") {
                format!("{dir}  ·  {}", item.size)
            } else {
                dir.to_string()
            };
            self.subject(a, r, item, &sub);
        } else {
            self.text(
                r.x + 3,
                r.y + 2,
                r.width - 6,
                &format!("已选 {} 项", m.targets.len()),
                STRONG,
            );
            self.text(
                r.x + 3,
                r.y + 3,
                r.width - 6,
                a.drive.view.display_dir(),
                GRAY,
            );
        }
    }
    fn info(&mut self, r: Rect, y: u16, label: &str, value: &str) {
        self.text(r.x + 3, y, 14, label, GRAY);
        self.text(r.x + 19, y, r.width - 22, value, FG);
    }

    fn highlight_option(&mut self, x: u16, y: u16, w: u16) {
        if self.plain {
            self.highlight(x, y, w);
        } else {
            self.frame.buffer_mut().set_style(
                Rect::new(x, y, w, 1),
                Style::default().bg(Color::Rgb(59, 59, 59)),
            );
        }
    }

    fn menu(&mut self, a: &App, m: &Modal, r: Rect) {
        let x = r.x + 3;
        let mut y = r.y + 2;
        if m.title != "菜单" {
            self.selection(a, m, r);
            y += 3;
        }
        for (i, &action) in m.buttons.iter().enumerate() {
            let label = match action {
                "下载" => "下载到本地",
                "复制" => "复制到…",
                "移动" => "移动到…",
                _ => action,
            };
            let (_, key) = m.binding(i);
            let danger = action == "移入回收站";
            if danger {
                self.rule(r, y - 1);
            }
            if i == m.choice {
                self.highlight_option(x - 1, y, r.width - 4);
                self.text(x, y, 1, "›", STRONG);
            }
            self.text(
                x + 3,
                y,
                r.width - 14,
                label,
                if danger {
                    DANGER
                } else if i == m.choice {
                    STRONG
                } else {
                    FG
                },
            );
            self.right(r.right() - 3, y, key, GRAY);
            self.hit(x - 1, y, r.width - 4, Target::Button(i));
            y += 2;
        }
    }
    fn conflict(&mut self, a: &App, r: Rect) {
        let x = r.x + 3;
        let y = r.y + 2;
        let file = Item::new("/项目/预算表.xlsx", "42 KB");
        self.subject(a, r, &file, &file.path);
        for (left, title, date, size) in [
            (x, "本地", "12-21 14:36", "48 KB"),
            (x + r.width / 2, "个人云", "12-21 14:30", "42 KB"),
        ] {
            self.text(left, y + 3, 20, title, GRAY);
            self.text(left, y + 4, 20, date, FG);
            self.text(left, y + 5, 20, size, FG);
        }
        self.rule(r, y + 7);
        for (i, (title, note)) in [
            ("保留两份", "另存本地副本"),
            ("使用本地版本", "覆盖云端文件"),
            ("跳过本次", "下次再处理"),
        ]
        .iter()
        .enumerate()
        {
            let row = y + 9 + i as u16 * 2;
            let picked = i == a.resolution;
            if picked {
                self.highlight_option(x - 1, row, r.width - 4);
            }
            self.text(x, row, 3, if picked { "(●)" } else { "( )" }, FG);
            self.text(x + 5, row, 1, &(i + 1).to_string(), GRAY);
            self.text(x + 8, row, 18, title, if picked { STRONG } else { FG });
            self.right(r.right() - 3, row, note, GRAY);
            self.hit(x - 1, row, r.width - 4, Target::Conflict(i));
        }
    }

    fn actions(&mut self, a: &App, m: &Modal, r: Rect) {
        let y = r.bottom() - 3;
        self.rule(r, y - 2);
        let mut end = r.right() - 3;
        for (i, &label) in m.buttons.iter().enumerate().rev() {
            let name = match label {
                "上传" => format!("上传 {} 项", m.upload.as_ref().unwrap().count()),
                "确认" if a.resolution == 1 => "确认覆盖".into(),
                _ => label.to_string(),
            };
            let (_, key) = m.binding(i);
            let text = format!("  {key} {name}  ");
            let danger = matches!(
                name.as_str(),
                "永久删除"
                    | "确认删除"
                    | "确认清空"
                    | "确认覆盖"
                    | "确认移入"
                    | "移除"
                    | "清除"
                    | "重置"
                    | "退出"
                    | "移除任务"
            );
            let w = width(&text);
            let x = match label {
                "关闭" => r.x + 3,
                "返回选择" | "手动输入路径" => r.x + 2,
                _ => end - w,
            };
            let color = if danger && self.alerts {
                DANGER
            } else {
                STRONG
            };
            if i == m.choice
                && m.directory.as_ref().is_none_or(|d| d.buttons_focused)
                && m.upload.as_ref().is_none_or(|u| u.buttons_focused)
            {
                let style = if self.plain {
                    Style::default().add_modifier(Modifier::REVERSED)
                } else {
                    Style::default()
                        .fg(BG)
                        .bg(color)
                        .add_modifier(Modifier::BOLD)
                };
                self.frame
                    .render_widget(Line::raw(text).style(style), Rect::new(x, y, w, 1));
            } else {
                self.text(x + 2, y, width(key), key, GRAY);
                self.text(
                    x + 3 + width(key),
                    y,
                    width(&name),
                    &name,
                    if danger { DANGER } else { FG },
                );
            }
            self.hit(x, y, w, Target::Button(i));
            end = x - 1;
        }
    }
}
