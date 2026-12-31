mod detail;
mod sent;

use super::{App, FG, GOLD, GRAY, Hit, Rect, STRONG, Screen, bytes, width};
use super::{GREEN, datetime, files, safe};
use crate::protocol::share::Record;
use crate::tui::app::share::Kind;
use crate::tui::app::share::{Mode, Panel};
use cloud139::share::Status;
use ratatui::style::Color;
use std::collections::HashMap;

impl Screen<'_, '_> {
    pub(super) fn share(&mut self, area: Rect, p: &mut Panel, kinds: &HashMap<String, Kind>) {
        if p.mode == Mode::Detail {
            self.share_detail(area, p, kinds);
            return;
        }
        let gap = 1 + self.row_gap;
        let (width_limit, height_limit) = match p.mode {
            Mode::Input | Mode::Code => (68, 11),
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
            Mode::Cancel => "确认删除分享",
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
            Mode::Detail => unreachable!(),
            Mode::Cancel => {
                header = format!(
                    "删除 {} 条分享后，链接将失效。原件和已转存副本保留",
                    p.cancel.len()
                );
                labels.extend(p.cancel.iter().map(|r| {
                    format!(
                        "{}  {}  {}",
                        r.name,
                        r.id,
                        status_label(r.status_at(chrono::Utc::now().timestamp())).0
                    )
                }));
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
        self.share_buttons(rect, p);
    }

    fn share_buttons(&mut self, rect: Rect, p: &Panel) {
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

fn icon(record: &Record, kinds: &HashMap<String, Kind>) -> &'static str {
    match kinds.get(&record.id) {
        Some(Kind::Folder) => "📁",
        Some(Kind::Multiple) => "🗂️",
        None => files::file_icon(&record.name),
    }
}

fn status_label(status: Status) -> (&'static str, Color) {
    match status {
        Status::Active => ("有效", FG),
        Status::Expired => ("已过期", GOLD),
        Status::Invalid => ("已失效", GRAY),
        Status::Unknown => ("未知", GRAY),
    }
}

fn absolute(time: Option<i64>) -> String {
    let mut text = datetime(time);
    if text == "-" {
        return "未知".into();
    }
    text.truncate(16);
    text
}

fn duration(seconds: u64) -> String {
    match seconds {
        0..3600 => format!("{} 分钟", seconds / 60),
        3600..86400 => format!("{} 小时", seconds / 3600),
        _ => format!("{} 天", seconds / 86400),
    }
}

fn expiry(end: i64, now: i64) -> (String, Color) {
    let diff = end.abs_diff(now);
    if end <= now {
        let text = if diff < 60 {
            "刚刚过期".into()
        } else {
            format!("已过期 {}", duration(diff))
        };
        (text, GOLD)
    } else {
        let text = if diff < 60 {
            "即将到期".into()
        } else {
            format!("剩余 {}", duration(diff))
        };
        (text, if diff < 3 * 86400 { GOLD } else { FG })
    }
}

fn validity(record: &Record, now: i64) -> (String, Color) {
    if record.status == Status::Invalid {
        ("—".into(), GRAY)
    } else if record.permanent == Some(true) {
        ("长期有效".into(), FG)
    } else if let Some(end) = record.expires_at {
        expiry(end, now)
    } else {
        ("未知".into(), GRAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiration_boundaries_and_timezone() {
        assert_eq!(absolute(Some(0)), "1970-01-01 08:00");
        assert_eq!(absolute(None), "未知");
        for (delta, label, ink) in [
            (259200, "剩余 3 天", FG),
            (259199, "剩余 2 天", GOLD),
            (3600, "剩余 1 小时", GOLD),
            (3599, "剩余 59 分钟", GOLD),
            (60, "剩余 1 分钟", GOLD),
            (59, "即将到期", GOLD),
            (0, "刚刚过期", GOLD),
            (-60, "已过期 1 分钟", GOLD),
            (-86400, "已过期 1 天", GOLD),
        ] {
            assert_eq!(expiry(1000 + delta, 1000), (label.to_owned(), ink));
        }
    }
}
