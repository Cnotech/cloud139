use super::{FG, GRAY, Hit, RED, STRONG, Screen, datetime, size};
use crate::protocol::{Decision, PlanRow};
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

pub(super) fn bounds(row_gap: u16) -> (u16, u16, &'static str) {
    // 检查和确认共用高度，最多四个选项，末项下方保留快捷键提示。
    (68, 22 + 2 * row_gap, "处理同步冲突")
}

impl Screen<'_, '_> {
    pub(super) fn conflict(
        &mut self,
        area: Rect,
        row: &PlanRow,
        decision: &Decision,
        upload: bool,
        can_change: bool,
    ) {
        self.subject(area, &row.source, &row.note);
        if row.choices.contains(&Decision::Overwrite) {
            self.text(
                Rect::new(area.x, area.y + 2, area.width, 1),
                if upload {
                    "使用本地版本将覆盖云端的同名文件。"
                } else {
                    "使用个人云版本将覆盖本地的同名文件。"
                },
                super::GOLD,
            );
        }
        let col = (area.width - 6) / 2;
        for (local, x, title) in [
            (true, area.x, "本地"),
            (false, area.right() - col, "个人云"),
        ] {
            let source = local == upload;
            let path = if source {
                &row.source.path
            } else {
                &row.target
            };
            self.text(Rect::new(x, area.y + 3, col, 1), title, GRAY);
            let line = Rect::new(x, area.y + 4, col, 1);
            if local {
                self.path(line, path, FG);
            } else {
                self.tail_text(line, &format!("cloud:{path}"), FG);
            }
            // 复核结果只提供来源的大小和修改时间。
            if source {
                self.text(Rect::new(x, area.y + 5, col, 1), &size(&row.source), GRAY);
                self.text(
                    Rect::new(x, area.y + 6, col, 1),
                    &datetime(row.source.modified),
                    GRAY,
                );
            }
        }
        self.divider(area, area.y + 7);
        if !can_change {
            let action = if *decision == Decision::Skip {
                "跳过本次"
            } else {
                "执行同步"
            };
            self.text(Rect::new(area.x, area.y + 9, area.width, 1), action, STRONG);
            return;
        }
        let stride = 1 + self.row_gap;
        for (i, choice) in row.choices.iter().enumerate() {
            let y = area.y + 9 + i as u16 * stride;
            let line = Rect::new(area.x, y, area.width, 1);
            let selected = std::mem::discriminant(choice) == std::mem::discriminant(decision);
            let (title, effect) = match choice {
                Decision::Skip => ("跳过本次", "下次再处理"),
                Decision::KeepBoth if upload => ("保留两份", "另存云端副本"),
                Decision::KeepBoth => ("保留两份", "另存本地副本"),
                Decision::Overwrite if upload => ("使用本地版本", "覆盖云端文件"),
                Decision::Overwrite => ("使用个人云版本", "覆盖本地文件"),
                Decision::Rename(_) => (
                    "另存为",
                    if let Decision::Rename(name) = decision {
                        name.as_str()
                    } else {
                        "输入新名称"
                    },
                ),
                Decision::Apply => (
                    "执行同步",
                    if upload {
                        "上传到个人云"
                    } else {
                        "下载到本地"
                    },
                ),
            };
            let mark = if selected { "(●)" } else { "( )" };
            self.text(line, mark, if selected { STRONG } else { GRAY });
            self.text(Rect::new(line.x + 5, y, 2, 1), &(i + 1).to_string(), GRAY);
            self.text(
                Rect::new(line.x + 8, y, 22, 1),
                title,
                if selected { STRONG } else { FG },
            );
            self.text(
                Rect::new(line.x + 30, y, line.width - 30, 1),
                effect,
                if *choice == Decision::Overwrite {
                    RED
                } else {
                    GRAY
                },
            );
            self.hit(line, Hit::Key(KeyCode::Char(char::from(b'1' + i as u8))));
        }
    }
}
