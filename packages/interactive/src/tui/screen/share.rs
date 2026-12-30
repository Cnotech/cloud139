use super::{FG, GOLD, GRAY, Hit, Rect, STRONG, Screen, bytes, width};
use crate::tui::app::share::{Mode, Panel};

impl Screen<'_, '_> {
    pub(super) fn share(&mut self, area: Rect, p: &mut Panel) {
        let w = area.width.saturating_sub(4).min(104);
        let h = area.height.saturating_sub(3).min(32);
        if w < 60 || h < 15 {
            return;
        }
        let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);

        let title = match p.mode {
            Mode::Settings => "分享设置",
            Mode::Confirm => "确认生成链接",
            Mode::Sent => "发出的分享",
            Mode::Detail => "分享详情",
            Mode::Cancel => "确认取消分享",
            Mode::Input => "打开分享链接",
            Mode::Code => "提取分享",
            Mode::Folder => "查看分享",
            Mode::Report => "分享结果",
        };
        self.modal(rect, title, false);
        let row = |i| Rect::new(rect.x + 3, rect.y + i, w - 6, 1);
        let mut labels = vec![];
        let mut header = String::new();
        match p.mode {
            Mode::Settings | Mode::Confirm => {
                header = format!(
                    "共 {} 项  {}{}  自动填充 {}  ·  目录包含全部子项",
                    p.sources.len(),
                    if p.mode == Mode::Settings {
                        "↑↓ 有效期 "
                    } else {
                        ""
                    },
                    ["长期有效", "7 天", "1 天"][p.expiry],
                    if p.auto { "开启" } else { "关闭" }
                );
                labels.extend(p.sources.iter().map(|r| r.path.clone()));
            }
            Mode::Sent => {
                header = format!(
                    "已加载 {} / {} 条  ·  已选 {} 条",
                    p.records.len(),
                    p.total,
                    p.selected.len()
                );
                if p.pending.is_none() && p.records.is_empty() && p.status.is_empty() {
                    header = "暂无发出的分享".into()
                }
                for r in &p.records {
                    labels.push(format!(
                        "{} {}  ·  {}  {}",
                        if p.selected.contains(&r.id) {
                            "✓"
                        } else {
                            " "
                        },
                        r.name,
                        r.state,
                        r.counts
                    ))
                }
            }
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
        if !matches!(p.mode, Mode::Sent | Mode::Folder) {
            labels = labels
                .into_iter()
                .flat_map(|text| {
                    super::files::wrapped(&text, w - 6)
                        .into_iter()
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .collect();
            p.text_rows = labels.len();
            p.scroll = p.scroll.min(labels.len().saturating_sub(1));
        }
        self.text(row(2), &header, GOLD);
        let gap = 1 + self.row_gap;
        let n = usize::from((h - 8) / gap);
        let first = (p.cursor() + 1).saturating_sub(n);
        for (i, text) in labels.iter().enumerate().skip(first).take(n) {
            let area = row(4 + (i - first) as u16 * gap);
            let selected = i == p.cursor() && matches!(p.mode, Mode::Sent | Mode::Folder);
            if selected {
                self.option(area)
            }
            self.text(area, text, if selected { STRONG } else { FG });
            self.hit(area, Hit::Row(i));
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
