use super::*;
use crate::tui::app::share::Directory;

pub(super) fn validity(dir: &Directory) -> String {
    if dir.permanent == Some(true) {
        "长期有效".into()
    } else if let Some(end) = dir.expires_at {
        expiry(end, chrono::Utc::now().timestamp()).0
    } else {
        "有效期未知".into()
    }
}
impl Screen<'_, '_> {
    pub(super) fn shared_folder(&mut self, rect: Rect, feedback: Rect, p: &mut Panel) {
        let dir = &mut p.folder;
        let left = rect.x + 3;
        let right = rect.right() - 3;
        let y = rect.y + 2;
        let valid = validity(dir);
        self.right(right, y, &valid, GRAY);
        self.tail_text(
            Rect::new(left, y, right - left - width(&valid) - 3, 1),
            &format!("{}  {}", dir.title, dir.path),
            GOLD,
        );
        let count = dir.nodes.len();
        if count == 0 {
            self.center(
                Rect::new(left, y + 1, right - left, feedback.y - y - 1),
                "空目录",
                GRAY,
            );
            return;
        }
        let summary = feedback.y - 1;
        let stride = 1 + self.row_gap;
        let header = y + 2;
        let first = header + stride;
        let end = summary;
        let rows = (end - first).div_ceil(stride) as usize;
        let name_x = left + 7 + if self.emoji { 3 } else { 0 };
        let room = right - name_x;
        dir.top = dir
            .top
            .min(dir.index)
            .max((dir.index + 1).saturating_sub(rows));
        let lines = files::wrapped(&files::label(&dir.nodes[dir.index], false), room)
            .len()
            .min((end - first) as usize);
        let visible = usize::from((end - first - lines as u16) / stride) + 1;
        dir.visible = visible;
        dir.top = dir.top.max((dir.index + 1).saturating_sub(visible));
        let items = dir.nodes.iter().enumerate().skip(dir.top).take(rows);
        let longest = items
            .clone()
            .map(|(_, v)| width(&files::label(v, false)))
            .max()
            .unwrap_or(0);
        let size = longest.saturating_add(13) <= room;
        let time = longest.saturating_add(32) <= room;
        let name_width = room - if size { 13 } else { 0 } - if time { 19 } else { 0 };
        let all = dir.checked.len() == count && dir.total == Some(count);
        let check = Rect::new(left + 3, header, 3, 1);
        self.text(check, if all { "[x]" } else { "[ ]" }, GRAY);
        self.hit(check, Hit::Key(KeyCode::Char('a')));
        self.text(Rect::new(name_x, header, name_width, 1), "名称", GRAY);
        if time {
            self.right(right - 13, header, "修改时间", GRAY);
        }
        if size {
            self.right(right, header, "大小", GRAY);
        }
        let mut y = first;
        for (index, item) in items {
            if y >= end {
                break;
            }
            let active = p.pending.is_none() && p.focus.is_none() && index == dir.index;
            let row = self.file_row(Rect::new(left, y, right - left, 1), index, active);
            self.file_prefix(row, dir.checked.contains(&index), files::icon(item));
            if time {
                self.right(right - 13, y, &absolute(item.modified), GRAY)
            }
            if size && !item.dir {
                self.right(
                    right,
                    y,
                    &item.size.map(bytes).unwrap_or_else(|| "未知".into()),
                    GRAY,
                )
            }
            let line = Rect::new(
                name_x,
                y,
                name_width,
                if index == dir.index { end - y } else { 1 },
            );
            y = self.file_name(row, line, &files::label(item, false), None, FG) + stride;
        }
        let count_text = if dir.total == Some(count) {
            format!("共 {count} 项")
        } else {
            format!("已加载 {count} 项")
        };
        self.text(Rect::new(left, summary, right - left, 1), &count_text, GRAY);
        if !dir.checked.is_empty() {
            let sum = dir.checked.iter().try_fold(0u64, |n, &i| {
                let item = &dir.nodes[i];
                if item.dir {
                    None
                } else {
                    n.checked_add(item.size?)
                }
            });
            let extra = sum.map(|s| format!(" · {}", bytes(s))).unwrap_or_default();
            let text = format!("已选 {} 项{extra}", dir.checked.len());
            let x = left + width(&count_text) + 3;
            self.text(
                Rect::new(x, summary, right.saturating_sub(x + 17), 1),
                &text,
                GREEN,
            );
        }
        self.right(right, summary, "Space 勾选", GRAY);
    }
}
