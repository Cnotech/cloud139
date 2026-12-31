use super::{App, FG, GOLD, GRAY, Hit, Rect, STRONG, Screen, bytes, width};
use crate::tui::app::share::{Mode, Panel};

impl Screen<'_, '_> {
    pub(super) fn share(&mut self, area: Rect, p: &mut Panel) {
        let gap = 1 + self.row_gap;
        let (width_limit, height_limit) = match p.mode {
            Mode::Input | Mode::Code => (68, 11),
            Mode::Detail => (80, 9 + 6 * gap),
            Mode::Settings => (80, 32),
            Mode::Cancel if p.cancel.len() <= 3 => (84, 10 + 5 * gap),
            _ => (104, 32),
        };
        let w = area.width.saturating_sub(4).min(width_limit);
        let mut labels = vec![];
        let mut h = area.height.saturating_sub(3).min(height_limit);
        if p.mode == Mode::Settings {
            for item in &p.sources {
                labels.extend(
                    super::files::wrapped(&item.path, w - 6)
                        .into_iter()
                        .map(str::to_owned),
                );
            }
            h = h.min(14 + labels.len().saturating_sub(1).min(18) as u16 * gap);
        }
        let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
        let first_row = 4;
        let mut list_end = h - 4;
        let title = match p.mode {
            Mode::Settings => "分享设置",
            Mode::Sent => return,
            Mode::Detail => "分享详情",
            Mode::Cancel => "确认取消分享",
            Mode::Input => "打开分享链接",
            Mode::Code => "输入提取码",
            Mode::Folder => "查看分享",
            Mode::Report => "分享结果",
        };
        self.modal(rect, title, false);
        let row = |i| Rect::new(rect.x + 3, rect.y + i, w - 6, 1);
        let mut header = String::new();
        match p.mode {
            Mode::Settings => {
                let scope = if p.sources.iter().any(|item| item.dir) {
                    "  ·  目录包含全部子项"
                } else {
                    ""
                };
                header = format!(
                    "分享内容  共 {} 项  ·  生成 1 条链接{scope}",
                    p.sources.len()
                );
                list_end = h - 9;
                self.divider(row(list_end), rect.y + list_end);
                let options = row(h - 7);
                self.text(options, "有效期", GRAY);
                let mut x = options.x + 10;
                for (i, period) in ["长期有效", "7 天", "1 天"].iter().enumerate() {
                    let selected = p.expiry == i;
                    let label = format!("{} {period}", if selected { "(●)" } else { "( )" });
                    let target = Rect::new(x, options.y, width(&label), 1);
                    self.text(target, &label, if selected { STRONG } else { FG });
                    if p.pending.is_none() {
                        self.hit(target, Hit::ShareExpiry(i));
                    }
                    x = target.right() + 3;
                }
                self.right(options.right(), options.y, "← → 选择", GRAY);
                let fill = row(h - 5);
                self.text(fill, "提取码", GRAY);
                let label = if p.auto {
                    "[✓] 自动填充"
                } else {
                    "[ ] 自动填充"
                };
                self.text(Rect::new(fill.x + 10, fill.y, width(label), 1), label, FG);
                self.right(fill.right(), fill.y, "t 切换", GRAY);
                if p.pending.is_none() {
                    self.hit(fill, Hit::Key(crossterm::event::KeyCode::Char('t')));
                }
            }
            Mode::Sent => return,
            Mode::Detail => {
                if let Some(d) = &p.detail {
                    header = d.title.clone();
                    labels.push(d.state.clone());
                    if !d.counts.is_empty() {
                        labels.push(d.counts.clone())
                    }
                    labels.push(format!(
                        "自动填充  {}",
                        match d.auto {
                            Some(true) => "开启",
                            Some(false) => "关闭",
                            None => "未知",
                        }
                    ));
                    if let Some(url) = &d.url {
                        labels.push(url.clone())
                    }
                    if let Some(code) = &d.code {
                        labels.push(format!("提取码  {code}"))
                    }
                }
            }
            Mode::Cancel => {
                header = format!(
                    "撤销 {} 条链接后将无法继续访问，保留原件和已转存副本",
                    p.cancel.len()
                );
                labels.extend(
                    p.cancel
                        .iter()
                        .map(|r| format!("{}  {}  {}", r.name, r.id, r.state)),
                );
            }
            Mode::Input | Mode::Code => {
                let (hint, value) = if p.mode == Mode::Input {
                    ("粘贴官方分享链接或一段分享文案", &p.input)
                } else {
                    ("输入四位提取码", &p.code)
                };
                header = hint.into();
                labels.push(format!("{}▏", "•".repeat(value.chars().count().min(58))));
            }
            Mode::Folder => {
                header = format!(
                    "{}   {}   已加载 {} 项",
                    p.folder.title,
                    p.folder.path,
                    p.folder.nodes.len()
                );
                labels.extend(p.folder.nodes.iter().map(|r| {
                    if r.folder {
                        format!("▸ {}/", r.name)
                    } else {
                        format!("  {}   {}", r.name, r.size.map(bytes).unwrap_or_default())
                    }
                }));
                if labels.is_empty() {
                    labels.push("空目录".into())
                }
            }
            Mode::Report => labels.clone_from(&p.report),
        }
        if !matches!(p.mode, Mode::Folder | Mode::Settings) {
            labels = labels
                .into_iter()
                .flat_map(|text| {
                    super::files::wrapped(&text, w - 6)
                        .into_iter()
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .collect();
        }
        if p.mode != Mode::Folder {
            p.text_rows = labels.len();
            p.scroll = p.scroll.min(labels.len().saturating_sub(1));
        }
        self.text(row(2), &header, GOLD);
        let n = usize::from((list_end - first_row).div_ceil(gap));
        let first = if p.mode == Mode::Settings {
            p.scroll = p.scroll.min(labels.len().saturating_sub(n));
            if labels.len() > n {
                self.right(
                    row(2).right(),
                    row(2).y,
                    &format!("↑↓ {}/{}", p.scroll + 1, labels.len()),
                    GRAY,
                );
            }
            p.scroll
        } else {
            (p.cursor() + 1).saturating_sub(n)
        };
        for (i, text) in labels.iter().enumerate().skip(first).take(n) {
            let area = row(first_row + (i - first) as u16 * gap);
            let selected = i == p.cursor() && matches!(p.mode, Mode::Folder);
            if selected {
                self.option(area)
            }
            self.text(area, text, if selected { STRONG } else { FG });
            if p.mode == Mode::Folder {
                self.hit(area, Hit::Row(i));
            }
        }
        self.text(
            row(h - 4),
            &p.status,
            if p.status.is_empty() { GRAY } else { GOLD },
        );
        let mut right = rect.right() - 3;
        for (i, (key, label)) in p.buttons().into_iter().enumerate().rev() {
            let x = if i == 0 {
                rect.x + 3
            } else {
                right.saturating_sub(width(label))
            };
            self.button(
                Rect::new(x, rect.bottom() - 2, width(label), 1),
                label,
                Hit::Key(key),
                p.focus == Some(i),
            );
            right = x.saturating_sub(2);
        }
    }
}

impl Screen<'_, '_> {
    pub(super) fn sent_shares(&mut self, area: Rect, app: &mut App) {
        let Some(panel) = &mut app.share else { return };
        let x = area.x + 2;
        let right = area.right() - 2;
        let footer = Rect::new(x, area.bottom() - 2, right - x, 1);
        let focused = !app.nav && app.tools.is_none();
        if panel.records.is_empty() {
            let message = if panel.sent_status().is_empty() {
                "暂无发出的分享"
            } else {
                panel.sent_status()
            };
            self.center(area, message, GRAY);
            return;
        }
        let stride = 1 + self.row_gap;
        let top = area.y + 3 + self.row_gap;
        let visible = (footer.y - top).div_ceil(stride) as usize;
        panel.sent.fit(panel.records.len(), visible);
        let col = right - 54;
        self.text(
            Rect::new(x + 5, area.y + 1, col - x - 5, 1),
            "分享内容",
            GRAY,
        );
        self.text(
            Rect::new(col, area.y + 1, right - col, 1),
            "状态  /  创建时间  /  有效期",
            GRAY,
        );
        self.divider(footer, area.y + 2);
        for (n, row) in panel
            .records
            .iter()
            .enumerate()
            .skip(panel.sent.top)
            .take(visible)
        {
            let y = top + (n - panel.sent.top) as u16 * stride;
            let selected = focused && panel.sent.index == n;
            self.entry(Rect::new(x, y, right - x, 1), n, selected);
            if selected {
                self.text(Rect::new(x, y, 1, 1), "›", STRONG);
            }
            let tick = Rect::new(x + 1, y, 3, 1);
            let checked = panel.selected.contains(&row.id);
            self.text(
                tick,
                if checked { "[✓]" } else { "[ ]" },
                if checked { GOLD } else { GRAY },
            );
            self.hit(tick, Hit::Check(n));
            self.text(
                Rect::new(x + 5, y, col - x - 6, 1),
                &row.name,
                if selected { STRONG } else { FG },
            );
            self.text(Rect::new(col, y, right - col, 1), &row.state, FG);
        }
        if !panel.sent_status().is_empty() {
            self.text(footer, panel.sent_status(), GOLD);
        } else if let Some(current) = panel.records.get(panel.sent.index) {
            self.text(footer, &current.counts, GRAY);
        }
    }
}
