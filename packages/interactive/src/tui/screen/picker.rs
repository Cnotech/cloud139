use super::super::app::{PickPurpose, Picker, Row};
use super::{
    FG, GRAY, Hit, STRONG, Screen, actions::Action, details::parent, files::icon, size, width,
};
use crate::protocol::View;
use crossterm::event::KeyCode;
use ratatui::{layout::Rect, style::Color};

impl Screen<'_, '_> {
    fn picker_heading(&mut self, area: Rect, picker: &Picker, local: bool) -> u16 {
        let path = if picker.listing.path.is_empty() {
            "—"
        } else {
            &picker.listing.path
        };
        if picker.is_source() {
            let label = if local {
                "本地目录"
            } else {
                "服务主机"
            };
            self.text(Rect::new(area.x, area.y, 10, 1), label, GRAY);
            self.path(
                Rect::new(area.x + 11, area.y, area.width - 11, 1),
                path,
                STRONG,
            );
            let target = picker.cloud_target.as_deref().unwrap_or("请选择目录");
            self.text(Rect::new(area.x, area.y + 1, 10, 1), "上传到", GRAY);
            self.tail_text(
                Rect::new(area.x + 11, area.y + 1, area.width - 11, 1),
                target,
                FG,
            );
            return area.y + 2;
        }
        match &picker.purpose {
            PickPurpose::Draft(draft) | PickPurpose::Retarget(draft)
                if draft.op == crate::protocol::Operation::Upload =>
            {
                let names = draft
                    .sources
                    .iter()
                    .take(2)
                    .map(|item| item.name.as_str())
                    .collect::<Vec<_>>()
                    .join("、");
                self.text(
                    area,
                    &format!("上传来源   {} 项 · {names}", draft.sources.len()),
                    STRONG,
                );
            }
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
                let source = matches!(picker.purpose, PickPurpose::RuleLocal(_)) == rule.upload;
                self.text(
                    area,
                    if source {
                        "选择来源目录"
                    } else {
                        "选择目标目录（同步将修改此目录）"
                    },
                    STRONG,
                )
            }
            PickPurpose::Source => unreachable!(),
        }
        let label = if matches!(picker.listing.query, View::Local(_)) {
            if local {
                "本地目录"
            } else {
                "服务主机"
            }
        } else {
            "云端目录"
        };
        self.text(Rect::new(area.x, area.y + 2, 10, 1), label, GRAY);
        let line = Rect::new(area.x + 11, area.y + 2, area.width - 12, 1);
        if matches!(picker.purpose, PickPurpose::RuleCloud(_)) {
            self.text(line, &format!("cloud:{path}"), STRONG);
        } else {
            self.path(line, path, STRONG);
        }
        area.y + 3
    }

    fn picker_filter(&mut self, area: Rect, picker: &Picker) {
        let icon = if self.emoji { "🔍" } else { "过滤" };
        let x = area.x + width(icon) + 1;
        let focused = picker.button.is_none() && !self.submitting;
        if picker.filtering() {
            self.shade(area, Color::Rgb(38, 38, 38));
        }
        self.text(area, icon, GRAY);
        if !picker.filtering() {
            if focused {
                self.hidden_cursor = Some((x, area.y).into());
            }
            self.text(
                Rect::new(x, area.y, area.right() - x, 1),
                "直接输入名称或拼音过滤",
                GRAY,
            );
            return;
        }
        let list = picker.visible_list();
        let matched = picker.match_count();
        let total = list.total.filter(|_| list.id != picker.listing.id);
        let status = if picker.listing.page == 0 {
            String::new()
        } else if list.error.is_some() || list.more && total.is_none() {
            let state = if list.error.is_some() {
                "加载失败"
            } else {
                "继续查找中…"
            };
            if matched == 0 {
                state.to_owned()
            } else {
                format!("已匹配 {matched} 项 · {state}")
            }
        } else {
            let count = total.unwrap_or(matched as u64);
            if count == 0 {
                String::new()
            } else {
                format!("匹配 {count} 项")
            }
        };
        self.right(area.right() - 1, area.y, &status, GRAY);
        let room = area.right().saturating_sub(x + width(&status) + 3);
        let text = super::safe(&picker.filter.text);
        let text = super::form::tail(&text, room);
        self.text(Rect::new(x, area.y, room, 1), text, STRONG);
        if focused {
            self.frame.set_cursor_position((x + width(text), area.y));
        }
    }

    pub(super) fn picker(&mut self, area: Rect, picker: &mut Picker, message: &str, local: bool) {
        let stride = 1 + self.row_gap;
        if let Some(cursor) = &mut picker.chosen {
            let feedback = self.actions(
                area,
                &[Action::new("Esc", "上一步", Hit::Key(KeyCode::Esc))],
                None,
            );
            let count = picker.selected.len();
            if count == 0 {
                self.center(
                    Rect {
                        height: feedback.y - area.y,
                        ..area
                    },
                    "尚未选择上传来源",
                    GRAY,
                );
                return;
            }
            self.text(area, &format!("已选 {count} 项"), STRONG);
            self.text(
                Rect::new(area.x, area.y + 1, area.width, 1),
                "取消勾选后，该项将从本次上传清单中移除。",
                GRAY,
            );
            self.divider(area, area.y + 2);
            let capacity = (feedback.y - area.y - 4).div_ceil(stride) as usize;
            cursor.fit(count, capacity);
            for (offset, item) in picker
                .selected
                .iter()
                .skip(cursor.top)
                .take(capacity)
                .enumerate()
            {
                let i = cursor.top + offset;
                let line = Rect::new(area.x, area.y + 3 + offset as u16 * stride, area.width, 1);
                if cursor.index == i {
                    self.highlight(line);
                    self.text(line, "›", STRONG);
                }
                self.hit(line, Hit::PickerRow(i));
                let check = Rect::new(area.x + 2, line.y, 3, 1);
                self.text(check, "[x]", FG);
                self.hit(check, Hit::PickerCheck(i));
                self.path(
                    Rect::new(area.x + 6, line.y, area.width - 18, 1),
                    &item.path,
                    FG,
                );
                self.right(area.right(), line.y, &size(item), GRAY);
            }
            self.text(feedback, "Space 取消勾选", GRAY);
            return;
        }
        let source = picker.is_source();
        let rule = self.picker_heading(area, picker, local);
        self.divider(area, rule);
        let tools: Vec<_> = picker
            .actions
            .iter()
            .filter(|(_, _, key)| picker.creating.is_none() || *key == KeyCode::Esc)
            .map(|&(label, key, code)| {
                let label = if code == KeyCode::Esc && picker.filtering() {
                    "清除过滤"
                } else {
                    label
                };
                Action::new(key, label, Hit::Key(code))
            })
            .collect();
        let feedback = self.actions(area, &tools, picker.button);
        self.picker_filter(Rect::new(area.x, rule + 1, area.width, 1), picker);
        let y = rule + 3;
        let hint_y = feedback.y - u16::from(source);
        let body = Rect::new(area.x, y, area.width, hint_y.saturating_sub(y));
        let viewport = body.height.div_ceil(stride);
        let count = picker.row_count();
        let cursor = picker.cursor_mut();
        cursor.fit(count, viewport as usize);
        let (top, focus) = (cursor.top, cursor.index);
        let list = picker.visible_list();
        if picker.listing.page == 0 {
            if let Some(error) = &list.error {
                self.center(
                    body,
                    &format!(
                        "{} · Enter 重试",
                        super::clipped(error, (area.width - 16).into())
                    ),
                    super::RED,
                );
            } else if list.pending.is_some() {
                self.center(body, "正在加载…", GRAY);
            }
        } else if picker.filtering()
            && picker.match_count() == 0
            && !list.more
            && list.error.is_none()
        {
            self.center(body, "没有匹配的项目", GRAY);
        } else if !picker.filtering() && list.items.is_empty() && !list.more {
            self.center(
                body,
                if source {
                    "当前目录为空"
                } else {
                    "没有子目录，可直接选用当前目录"
                },
                GRAY,
            );
        }
        if picker.creating.is_some() {
            self.text(feedback, "正在新建文件夹…", super::GOLD);
        } else if !message.is_empty() && !(picker.listing.page == 0 && list.error.is_some()) {
            self.text(feedback, message, super::RED);
        }
        for (offset, index) in (top..count).take(viewport as usize).enumerate() {
            let line = Rect::new(area.x, y + offset as u16 * stride, area.width, 1);
            if focus == index {
                if picker.button.is_none() {
                    self.highlight(Rect::new(line.x - 1, line.y, line.width + 2, 1));
                    self.text(line, "›", STRONG);
                } else if source {
                    self.text(line, "›", GRAY);
                }
            }
            self.hit(line, Hit::PickerRow(index));
            let line = Rect::new(line.x + 2, line.y, line.width.saturating_sub(2), 1);
            match picker.row(index) {
                Some(Row::Parent) => self.parent_row(line),
                Some(Row::More) => {
                    self.more_row(line, list);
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
        if source && !picker.selected.is_empty() {
            self.text(
                Rect::new(area.x, hint_y, area.width, 1),
                &format!("已选 {} 项", picker.selected.len()),
                GRAY,
            );
        }
    }
}
