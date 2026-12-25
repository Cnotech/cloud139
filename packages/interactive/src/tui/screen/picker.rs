use super::super::app::{PickPurpose, Picker, Row, picker_parent};
use super::{
    FG, GOLD, GRAY, Hit, STRONG, Screen, actions::Action, clipped, details::parent, files::icon,
    safe, size, width,
};
use crate::protocol::{Operation, View};
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

impl Screen<'_, '_> {
    fn picker_heading(&mut self, area: Rect, picker: &Picker) -> u16 {
        let path = if picker.listing.path.is_empty() {
            "服务主机默认目录"
        } else {
            &picker.listing.path
        };
        if picker.is_source() {
            self.path(area, path, STRONG);
            let target = picker.cloud_target.as_deref().unwrap_or("请选择目录");
            let count = format!("已选 {} 项", picker.selected.len());
            self.right(area.right() - 3, area.y + 1, &count, GRAY);
            self.text(
                Rect::new(area.x, area.y + 1, area.width - width(&count) - 5, 1),
                &format!("上传到  {target}"),
                GRAY,
            );
            return area.y + 2;
        }
        match &picker.purpose {
            PickPurpose::Draft(draft) | PickPurpose::Retarget(draft) => {
                if let [item] = draft.sources.as_slice() {
                    let mut x = area.x;
                    if self.emoji {
                        self.text(Rect::new(x, area.y, 2, 1), icon(item), FG);
                        x += 3;
                    }
                    self.text(
                        Rect::new(x, area.y, area.right() - x, 1),
                        &item.name,
                        STRONG,
                    );
                    x += width(&item.name).min(area.width);
                    if x + 4 < area.right() {
                        self.text(
                            Rect::new(x, area.y, area.right() - x, 1),
                            &format!("  ·  {}", parent(item)),
                            GRAY,
                        );
                    }
                } else {
                    let first = draft.sources.first().map_or("", |i| i.name.as_str());
                    self.text(
                        area,
                        &format!("已选 {} 项  ·  {first} 等", draft.sources.len()),
                        STRONG,
                    );
                }
            }
            PickPurpose::DefaultDownload => self.text(area, "仅更改本次会话的默认下载目录", STRONG),
            PickPurpose::PickerTarget => self.text(area, "选择上传文件的保存位置", STRONG),
            PickPurpose::RuleLocal(rule) | PickPurpose::RuleCloud(rule) => {
                self.text(area, &rule.name, STRONG)
            }
            PickPurpose::Source => unreachable!(),
        }
        let label = if matches!(picker.listing.query, View::Local(_)) {
            "服务主机"
        } else {
            "云端目录"
        };
        self.text(Rect::new(area.x, area.y + 2, 10, 1), label, GRAY);
        self.path(
            Rect::new(area.x + 11, area.y + 2, area.width - 12, 1),
            path,
            STRONG,
        );
        area.y + 3
    }

    pub(super) fn picker(&mut self, area: Rect, picker: &mut Picker, message: &str) {
        let source = picker.is_source();
        let rule = self.picker_heading(area, picker);
        self.divider(area, rule);
        let mut tools = vec![Action::new(
            "e",
            "手动输入路径",
            Hit::Key(KeyCode::Char('e')),
        )];
        if source {
            tools.push(Action::new("t", "更改目标", Hit::Key(KeyCode::Char('t'))));
        }
        tools.push(Action::new("Esc", "取消", Hit::Key(KeyCode::Esc)));
        tools.push(Action::new(
            "F9",
            match &picker.purpose {
                PickPurpose::Source | PickPurpose::RuleLocal(_) => "下一步",
                PickPurpose::DefaultDownload => "保存",
                PickPurpose::RuleCloud(_) => "预览同步",
                PickPurpose::PickerTarget => "选用此目录",
                PickPurpose::Draft(d) | PickPurpose::Retarget(d) => match d.op {
                    Operation::Copy => "复制到此处",
                    Operation::Move => "移动到此处",
                    Operation::Download => "预览下载",
                    _ => "预览上传",
                },
            },
            Hit::Key(KeyCode::F(9)),
        ));
        let controls_y = self.actions(area, &tools, None);
        let y = rule + 2;
        let stride = if area.height >= 20 { 2 } else { 1 };
        let available = controls_y.saturating_sub(y + 1);
        let parent = picker_parent(picker);
        let count = picker.listing.count(parent);
        let selected_height =
            u16::from(source && !picker.selected.is_empty() && available >= 5) * 2;
        let viewport = available.saturating_sub(selected_height).div_ceil(stride);
        picker.listing.cursor.fit(count, viewport as usize);
        let hint = Rect::new(area.x, controls_y - 1, area.width, 1);
        if picker.listing.items.is_empty()
            && !picker.listing.more
            && picker.listing.page > 0
            && picker.listing.error.is_none()
        {
            self.text(
                Rect::new(area.x + 2, y + 2, area.width - 2, 1),
                if source {
                    "当前目录为空"
                } else {
                    "没有子目录，可直接选用当前目录"
                },
                GRAY,
            );
        }
        let status = if let Some(error) = &picker.listing.error {
            format!("{error} · Enter 重试")
        } else if picker.listing.pending.is_some() {
            "正在加载…".into()
        } else if message.is_empty() {
            if source {
                self.button(
                    Rect {
                        x: area.right() - 24,
                        ..hint
                    },
                    "a 添加来源",
                    Hit::Key(KeyCode::Char('a')),
                    false,
                );
                self.button(
                    Rect {
                        x: area.right() - 10,
                        ..hint
                    },
                    "x 移除末项",
                    Hit::Key(KeyCode::Char('x')),
                    false,
                );
                "↑↓ 移动   Enter 进入   空格 勾选".into()
            } else {
                "↑↓ 移动   Enter 进入   ← 上一级   F9 使用当前目录".into()
            }
        } else {
            message.into()
        };
        self.text(hint, &status, GRAY);
        for (offset, index) in (picker.listing.cursor.top..count)
            .take(viewport as usize)
            .enumerate()
        {
            let line = Rect::new(area.x, y + offset as u16 * stride, area.width, 1);
            if picker.listing.cursor.index == index {
                self.highlight(Rect::new(line.x - 1, line.y, line.width + 2, 1));
                self.text(line, "›", STRONG);
            }
            self.hit(line, Hit::PickerRow(index));
            let line = Rect::new(line.x + 2, line.y, line.width.saturating_sub(2), 1);
            match picker.listing.row(index, parent) {
                Some(Row::Parent) => self.parent_row(line),
                Some(Row::More) => {
                    let label = if picker.listing.pending.is_some() {
                        "正在加载…"
                    } else {
                        "加载更多"
                    };
                    self.text(line, label, GOLD);
                }
                Some(Row::Entry(item)) => {
                    let mut inset = if source { 4 } else { 0 };
                    if source {
                        let checked = picker
                            .selected
                            .iter()
                            .any(|selected| selected.path == item.path);
                        let mark = if checked { "[x]" } else { "[ ]" };
                        let check = Rect::new(line.x, line.y, 3, 1);
                        self.text(check, mark, if checked { STRONG } else { GRAY });
                        self.hit(check, Hit::PickerCheck(index));
                    }
                    if self.emoji {
                        self.text(
                            Rect::new(line.x + inset, line.y, 2, 1),
                            super::files::icon(item),
                            FG,
                        );
                        inset += if source { 3 } else { 4 };
                    }
                    let detail = if item.dir {
                        "›".to_owned()
                    } else {
                        size(item)
                    };
                    self.right(line.right(), line.y, &detail, GRAY);
                    let suffix = if item.dir { "/" } else { "" };
                    self.text(
                        Rect::new(
                            line.x + inset,
                            line.y,
                            line.width.saturating_sub(inset + width(&detail) + 2),
                            1,
                        ),
                        &format!("{}{suffix}", item.name),
                        FG,
                    );
                }
                None => {}
            }
        }
        if selected_height > 0 {
            let label = picker
                .selected
                .iter()
                .map(|item| item.path.as_str())
                .collect::<Vec<_>>()
                .join(" · ");
            let row = Rect::new(
                area.x,
                controls_y - 1 - selected_height,
                area.width,
                selected_height,
            );
            self.paragraph(
                row,
                &format!("已选：{}", clipped(&safe(&label), area.width as usize * 2)),
                GRAY,
            );
        }
    }
}
