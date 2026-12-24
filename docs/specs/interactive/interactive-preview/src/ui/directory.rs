use super::*;
use crate::app::Modal;

impl Screen<'_, '_> {
    pub(super) fn directory(&mut self, a: &App, m: &Modal, r: Rect) {
        let d = m.directory.as_ref().unwrap();
        let x = r.x + 3;
        let end = r.right() - 3;
        let w = end - x;
        let y = r.y + 2;
        let items = if let Some(u) = m.previous.as_ref().and_then(|p| p.upload.as_ref()) {
            &u.selected
        } else {
            &m.targets
        };
        if let [item] = items.as_slice() {
            let offset = if a.emoji {
                self.text(x, y, 2, item.icon(), FG);
                3
            } else {
                0
            };
            self.text(x + offset, y, w - offset, item.name(), STRONG);
            let start = x + offset + width(item.name()) + 2;
            let src = if item.parent().is_empty() {
                "/"
            } else {
                item.parent()
            };
            self.text(
                start,
                y,
                end.saturating_sub(start),
                &format!("·  {src}"),
                GRAY,
            );
        } else if items.is_empty() {
            self.text(x, y, w, "选择上传文件的保存位置", STRONG);
        } else {
            self.text(
                x,
                y,
                w,
                &format!("已选 {} 项   ·  {} 等", items.len(), items[0].name()),
                STRONG,
            );
        }
        self.text(
            x,
            y + 2,
            10,
            if d.server {
                "服务端本机"
            } else {
                "云端目录"
            },
            GRAY,
        );
        let mut tail = d.path.as_str();
        while width(tail) > w - 13 {
            tail = &tail[tail.chars().next().unwrap().len_utf8()..];
        }
        if tail != d.path {
            self.text(x + 11, y + 2, 1, "…", GRAY);
        }
        self.text(x + 12, y + 2, w - 12, tail, STRONG);
        self.rule(r, y + 3);

        let first = y + 5;
        let visible = usize::from((r.bottom() - 7 - first).div_ceil(2));
        let top = (d.cursor + 1).saturating_sub(visible);
        let parent = d.has_parent();
        for (i, path) in d.rows.iter().enumerate().skip(top).take(visible) {
            let row = first + (i - top) as u16 * 2;
            if i == d.cursor && !d.buttons_focused {
                self.highlight(x - 1, row, w + 2);
                self.text(x, row, 1, "›", STRONG);
            }
            self.hit(x - 1, row, w + 2, Target::DirectoryRow(i));
            let up = parent && i == 0;
            let name_x = if a.emoji {
                if up {
                    self.text(x + 2, row, 3, "⮌  ", GRAY);
                } else {
                    self.text(x + 2, row, 2, "📁", FG);
                }
                x + 6
            } else {
                x + 2
            };
            if up {
                self.text(name_x, row, 6, "上一级", GRAY);
            } else {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.text(name_x, row, w - 9, &format!("{name}/"), FG);
                self.right(end, row, "›", GRAY);
            }
        }
        if d.rows.len() == usize::from(parent) {
            self.text(
                x + 2,
                first + 2,
                w - 2,
                "没有子目录，可直接选用当前目录",
                GRAY,
            );
        }
        if m.error.is_empty() {
            let hint = if d.buttons_focused {
                "← → 切换操作    Enter 确认    ↑ ↓ 返回列表"
            } else {
                "↑↓ 移动   Enter 进入   ← 上一级   F9 使用当前目录"
            };
            self.text(x, r.bottom() - 6, w - 10, hint, GRAY);
        }
        if d.rows.len() > visible {
            self.right(
                end,
                r.bottom() - 6,
                &format!("{} / {}", d.cursor + 1, d.rows.len()),
                GRAY,
            );
        }
    }
}
