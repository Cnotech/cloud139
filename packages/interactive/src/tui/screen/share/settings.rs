use super::super::{RED, actions::Action};
use super::{FG, GOLD, GRAY, Hit, Panel, Rect, STRONG, Screen, files, safe, width};
use crate::tui::app::share::{CREATE_BUTTONS, Setting};
use crossterm::event::KeyCode;

fn summary(panel: &Panel) -> (String, &'static str) {
    let dirs = panel.sources.iter().filter(|item| item.dir).count();
    let combined = "合并为 1 条链接";
    match (dirs, panel.sources.len() - dirs) {
        (0, files) => (format!("将分享 {files} 个文件"), combined),
        (_, 0) => (format!("将分享 {dirs} 个目录及其全部子项"), combined),
        (_, files) => (
            format!("将分享 {dirs} 个目录和 {files} 个文件"),
            "包含目录下的全部子项，合并为 1 条链接",
        ),
    }
}

impl Screen<'_, '_> {
    pub(super) fn share_settings(&mut self, area: Rect, p: &mut Panel) {
        let w = 72.min(area.width - 4);
        let inner = w - 6;
        let indent = if self.emoji { 3 } else { 0 };
        let mut paths = Vec::new();
        // 清单以终端行计算滚动距离。只在不同条目间留白，路径续行与首行文字对齐。
        for (index, item) in p.sources.iter().enumerate() {
            if index > 0 && self.row_gap > 0 {
                paths.push(None);
            }
            let path = safe(&item.path);
            for (part, text) in files::wrapped(&path, inner - indent)
                .into_iter()
                .enumerate()
            {
                paths.push(Some((index, part == 0, text.to_owned())));
            }
        }

        let multiple = p.sources.len() > 1;
        let first = 4 + u16::from(multiple);
        let fixed = first + 11 + self.row_gap;
        let h = (fixed + paths.len().min(18) as u16).min(area.height - 2);
        let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
        self.modal(rect, "创建分享链接", false);
        let body = Rect::new(rect.x + 3, rect.y + 2, inner, h - 4);
        let row = |y| Rect::new(body.x, y, inner, 1);
        let ready = p.pending.is_none();
        // 预检只保留取消，提交时停用全部按钮。两阶段共用表单的提示行。
        let visible_buttons = match &p.pending {
            None => &CREATE_BUTTONS[..],
            Some((_, action)) if action.writes() => &[],
            Some(_) => &CREATE_BUTTONS[..1],
        };
        let buttons: Vec<_> = visible_buttons
            .iter()
            .map(|&(key, name, label)| Action::new(name, label, Hit::Key(key)))
            .collect();
        let divider = self.actions(body, &buttons, if ready { p.focus } else { None });
        self.text(row(divider - 1), &p.status, if ready { RED } else { GOLD });
        let code_row = divider - 3;
        let expiry = code_row - 1 - self.row_gap;
        self.divider(body, expiry - 2);
        let start = rect.y + first;
        p.path_height = usize::from(expiry - 2 - start);
        p.text_rows = paths.len();
        p.scroll = p.scroll.min(paths.len().saturating_sub(p.path_height));
        let visible = &paths[p.scroll..(p.scroll + p.path_height).min(paths.len())];
        let mut heading = row(body.y);
        if ready && paths.len() > p.path_height {
            let position = if multiple {
                let mut items = visible.iter().flatten().map(|(i, _, _)| i + 1);
                let first = items.next().unwrap_or(1);
                let last = items.next_back().unwrap_or(first);
                if first == last {
                    format!("{first}/{}", p.sources.len())
                } else {
                    format!("{first}–{last}/{}", p.sources.len())
                }
            } else {
                format!(
                    "{}–{}/{} 行",
                    p.scroll + 1,
                    p.scroll + visible.len(),
                    paths.len()
                )
            };
            let hint = format!("PgUp/PgDn  {position}");
            self.right(body.right(), body.y, &hint, GRAY);
            heading.width = inner.saturating_sub(width(&hint) + 1);
        }
        let (title, note) = summary(p);
        self.text(heading, &title, STRONG);
        if multiple {
            self.text(row(body.y + 1), note, GRAY);
        }
        for (offset, entry) in visible.iter().enumerate() {
            let Some((index, first, text)) = entry else {
                continue;
            };
            let line = row(start + offset as u16);
            if self.emoji && *first {
                self.text(line, files::icon(&p.sources[*index]), FG);
            }
            self.text(
                Rect::new(line.x + indent, line.y, inner - indent, 1),
                text,
                FG,
            );
            if ready {
                self.hit(line, Hit::Body);
            }
        }

        self.share_options(body, p, expiry, code_row);
    }

    fn share_options(&mut self, body: Rect, p: &Panel, expiry: u16, code_row: u16) {
        let row = |y| Rect::new(body.x, y, body.width, 1);
        let ready = p.pending.is_none();
        let active = ready && p.focus.is_none();
        for (field, y, label) in [
            (Setting::Expiry, expiry, "有效期"),
            (Setting::NoCode, code_row, "提取码"),
        ] {
            let focused = active && p.setting == field;
            if focused {
                self.highlight(row(y));
            }
            let marker = if focused { "›" } else { " " };
            self.text(
                row(y),
                &format!("{marker} {label}"),
                if focused { STRONG } else { GRAY },
            );
        }
        let mut x = body.x + 12;
        for (i, period) in ["长期有效", "7 天", "1 天"].iter().enumerate() {
            let selected = p.expiry == i;
            let mark = if selected { "✓" } else { " " };
            let label = format!("{mark} {period}");
            let target = Rect::new(x, expiry, width(&label), 1);
            self.text(target, &label, if selected { STRONG } else { FG });
            if ready {
                self.hit(target, Hit::ShareExpiry(i));
            }
            x = target.right() + 3;
        }
        let mark = if p.no_code { "✓" } else { " " };
        let label = format!("[{mark}] 无需提取码");
        let target = Rect::new(body.x + 12, code_row, width(&label), 1);
        self.text(target, &label, FG);
        if ready {
            self.hit(target, Hit::Key(KeyCode::Char('t')));
        }
        if active {
            let (x, y, hint) = match p.setting {
                Setting::Expiry => (x, expiry, "← →"),
                Setting::NoCode => (target.right() + 3, code_row, "Enter 切换"),
            };
            self.text(Rect::new(x, y, width(hint), 1), hint, GRAY);
        }
    }
}
