use super::*;
use crate::app::Modal;

impl Screen<'_, '_> {
    pub(super) fn upload(&mut self, a: &App, m: &Modal, r: Rect) {
        let Some(u) = &m.upload else { return };
        let x = r.x + 3;
        let end = r.right() - 3;
        let w = end - x;
        let y = r.y + 2;
        let review = u.reviewing();
        let (count, header, summary) = if review {
            (
                u.review.len(),
                format!("上传到  {}", u.dest),
                format!(
                    "已选 {} 项   ·   将上传 {} 项   ·   跳过 {} 项",
                    u.selected.len(),
                    u.count(),
                    u.review.len() - u.count()
                ),
            )
        } else {
            (
                u.local.row_count(),
                u.local.view.display_dir().to_owned(),
                format!("上传到  {}", u.dest),
            )
        };
        self.text(x, y, w, &header, STRONG);
        self.text(x, y + 1, w - if review { 0 } else { 14 }, &summary, GRAY);
        self.rule(r, y + 2);
        let first = y + 4;
        let stride = if review || r.height >= 25 { 2 } else { 1 };
        let visible = usize::from((r.bottom() - 7 - first).div_ceil(stride));
        let top = (u.cursor() + 1).saturating_sub(visible);
        let last = (top + visible).min(count);
        for i in top..last {
            let row = first + (i - top) as u16 * stride;
            let active = i == u.cursor();
            if active {
                if !u.buttons_focused {
                    self.highlight(x - 1, row, w + 2);
                }
                self.text(
                    x,
                    row,
                    1,
                    "›",
                    if u.buttons_focused { GRAY } else { STRONG },
                );
            }
            self.hit(x - 1, row, w + 2, Target::UploadRow(i));
            let check = x + 2;
            if review {
                let plan = &u.review[i];
                let item = &u.selected[i];
                let (label, color) = if plan.skip {
                    ("同名，跳过".to_string(), GOLD)
                } else if plan.conflict {
                    (format!("保留为 {}", plan.name), FG)
                } else {
                    (item.size.clone(), GRAY)
                };
                self.text(
                    check,
                    row,
                    w - 4 - width(&label),
                    &item.path,
                    if plan.skip { GRAY } else { FG },
                );
                self.right(end, row, &label, color);
                continue;
            }
            let file = check + 4;
            match u.local.row(i) {
                Some(Row::Parent) => {
                    if a.emoji {
                        self.text(check, row, 3, "⮌  ", GRAY);
                    }
                    self.text(if a.emoji { file } else { check }, row, 6, "上一级", GRAY);
                }
                Some(Row::Item(index)) => {
                    let item = &u.local.files[index];
                    let checked = u.selected.iter().any(|v| v.path == item.path);
                    self.button(
                        check,
                        row,
                        if checked { "[x]" } else { "[ ]" },
                        if checked { STRONG } else { GRAY },
                        Target::UploadCheck(i),
                    );
                    if a.emoji {
                        self.text(file, row, 2, item.icon(), FG);
                    }
                    let name = format!("{}{}", item.name(), if item.folder() { "/" } else { "" });
                    self.text(
                        file + if a.emoji { 3 } else { 0 },
                        row,
                        w - 23,
                        &name,
                        if item.folder() { STRONG } else { FG },
                    );
                    self.right(end, row, if item.folder() { "›" } else { &item.size }, GRAY);
                }
                _ => {}
            }
        }
        if !review && u.local.rows.is_empty() {
            self.text(x + 6, first + stride, 24, "此目录为空", GRAY);
        }
        let hint = if review && u.review.iter().any(|plan| plan.conflict) {
            "↑↓ 移动   空格 跳过 / 保留两份   ←→ 选操作   Enter 确认"
        } else if u.buttons_focused {
            "← → 切换操作    Enter 确认    ↑ ↓ 返回列表"
        } else if review {
            "↑ ↓ 移动    Tab 操作"
        } else {
            "↑↓ 移动   Enter 进入   空格 勾选   Tab 操作"
        };
        if m.error.is_empty() {
            self.text(x, r.bottom() - 6, w - 12, hint, GRAY);
        }
        if count > visible {
            self.right(
                end,
                r.bottom() - 6,
                &format!("{} / {}", u.cursor() + 1, count),
                GRAY,
            );
        }
        if !review {
            self.text(
                end - 12,
                y + 1,
                12,
                &format!("已选 {} 项", u.selected.len()),
                GRAY,
            );
        }
    }
}
