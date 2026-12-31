use super::super::app::{Dialog, Field};
use super::{GRAY, Hit, RED, STRONG, Screen, actions::Action, safe, width};
use crate::protocol::Operation;
use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use unicode_width::UnicodeWidthChar;

pub(super) fn tail(value: &str, room: u16) -> &str {
    let mut remaining = room;
    let mut start = value.len();
    for (index, ch) in value.char_indices().rev() {
        let w = ch.width().unwrap_or_default() as u16;
        if w > remaining {
            break;
        }
        start = index;
        remaining -= w;
    }
    &value[start..]
}

impl Screen<'_, '_> {
    pub(super) fn text_input(&mut self, field: Rect, value: &str, at: usize, focused: bool) {
        let before = safe(value[..at].rsplit('\n').next().unwrap_or(""));
        let after = safe(value[at..].split('\n').next().unwrap_or(""));
        let before = tail(&before, field.width.saturating_sub(3));
        if focused {
            self.highlight(field);
            self.frame
                .set_cursor_position((field.x + 1 + width(before), field.y));
        }
        self.text(
            Rect::new(field.x + 1, field.y, field.width - 2, 1),
            &format!("{before}{after}"),
            STRONG,
        );
    }

    pub(super) fn masked_input(&mut self, field: Rect, value: &str, at: usize, focused: bool) {
        let room = usize::from(field.width.saturating_sub(2));
        if focused {
            let before = value[..at].chars().count().min(room);
            self.highlight(field);
            self.frame
                .set_cursor_position((field.x + 1 + before as u16, field.y));
        }
        let length = value.chars().count().min(room);
        self.text(field, &format!(" {}", "•".repeat(length)), STRONG);
    }

    pub(super) fn form(
        &mut self,
        area: Rect,
        dialog: &Dialog,
        message: &str,
        base: &str,
        cancel: &str,
    ) {
        let Dialog::Input {
            value,
            at,
            field,
            button,
            ..
        } = dialog
        else {
            unreachable!()
        };
        let at = *at;
        let (label, action) = match field {
            Field::Search { scoped: false } => ("按名称搜索个人云   ·   Tab 切换范围", "搜索"),
            Field::Search { scoped: true } => ("当前目录及子目录   ·   Tab 切换范围", "搜索"),
            Field::Path => ("云端目录路径", "跳转"),
            Field::PickerPath => ("输入绝对路径或相对当前目录的路径", "定位"),
            Field::Name(draft) if draft.op == Operation::Rename => ("新名称", "保存"),
            Field::Name(_) => ("目录名称", "创建"),
            Field::Parallel => ("上传、下载和同步合计，按文件计数（1–16）", "保存"),
            Field::UploadPath => ("每行一条文件或目录路径", "添加到已选"),
            Field::RulePattern { regex: true, .. } => {
                ("正则表达式 · 匹配相对路径，目录分隔符为 /", "保存")
            }
            Field::RulePattern { regex: false, .. } => {
                ("通配符 · * 匹配任意字符，? 匹配单个非 / 字符", "保存")
            }
            Field::RuleStability => ("请输入正整数，单位为秒", "保存"),
            Field::RuleInterval => ("请输入正整数，单位为分钟", "保存"),
            Field::RuleName => ("为这条同步规则命名", "保存"),
            Field::DecisionName { .. } => ("另存为", "保存"),
        };
        let upload = matches!(field, Field::UploadPath);
        let mut buttons = vec![Action::new("Esc", cancel, Hit::Key(KeyCode::Esc))];
        if upload {
            buttons.push(Action::new("F8", "定位目录", Hit::Key(KeyCode::F(8))));
        }
        buttons.push(Action::new("F9", action, Hit::Key(KeyCode::F(9))));
        let feedback = self.actions(area, &buttons, *button);
        let divider = feedback.bottom();
        if upload {
            self.path(area, base, GRAY);
            self.text(
                Rect::new(area.x, divider - 2, area.width, 1),
                "Shift+Enter 换行",
                GRAY,
            );
        }
        let multiline = matches!(field, Field::UploadPath);
        let y = if multiline {
            area.y + 1 + u16::from(upload)
        } else {
            divider.saturating_sub(3).max(area.y + 1)
        };
        if y > area.y + 1 {
            match field {
                Field::Name(draft) => {
                    if let Some(item) = draft.sources.first() {
                        self.subject(area, item, super::details::parent(item));
                    } else {
                        self.text(area, "创建位置", STRONG);
                        self.path(
                            Rect::new(area.x, area.y + 1, area.width, 1),
                            &draft.target,
                            GRAY,
                        );
                    }
                }
                Field::Path => {
                    self.text(area, "当前目录", GRAY);
                    self.path(
                        Rect::new(area.x + 10, area.y, area.width - 10, 1),
                        base,
                        STRONG,
                    );
                    self.text(
                        Rect::new(area.x, y + 1, area.width, 1),
                        "以 / 开头从根目录查找，否则从当前目录查找。",
                        GRAY,
                    );
                }
                Field::PickerPath => self.path(area, base, STRONG),
                _ => {}
            }
        }
        self.text(Rect::new(area.x, y - 1, area.width, 1), label, GRAY);
        let rows = if multiline { divider - y - 2 } else { 1 };
        self.hit(Rect::new(area.x, y, area.width, rows), Hit::Input);
        let y = if multiline {
            let current = value[..at].bytes().filter(|b| *b == b'\n').count();
            let rows = rows as usize;
            let first = (current + 1).saturating_sub(rows);
            for (i, line) in value.split('\n').skip(first).take(rows).enumerate() {
                if first + i != current {
                    self.text(
                        Rect::new(area.x + 1, y + i as u16, area.width - 2, 1),
                        line,
                        STRONG,
                    );
                }
            }
            y + (current - first) as u16
        } else {
            y
        };
        self.text_input(
            Rect::new(area.x, y, area.width, 1),
            value,
            at,
            !self.submitting && button.is_none(),
        );
        if let Field::Name(draft) = field
            && draft.sources.is_empty()
            && !value.is_empty()
        {
            let path = format!("{}/{}", draft.target.trim_end_matches('/'), value);
            self.text(Rect::new(area.x, y + 1, 10, 1), "完整路径", GRAY);
            self.tail_text(
                Rect::new(area.x + 10, y + 1, area.width - 10, 1),
                &path,
                GRAY,
            );
        }
        if self.submitting {
            return;
        }
        if let Field::RulePattern { regex: true, .. } = field
            && !value.is_empty()
            && let Err(error) = regex::Regex::new(value)
        {
            let hint = error.to_string();
            self.text(
                feedback,
                &format!("正则表达式无效 · {}", hint.lines().last().unwrap_or("")),
                RED,
            );
        } else if !message.is_empty() {
            self.text(feedback, message, RED);
        }
    }
}
