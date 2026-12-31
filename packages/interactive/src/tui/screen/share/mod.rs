mod detail;
mod folder;
mod sent;
mod settings;

use super::{App, FG, GOLD, GRAY, Hit, Rect, STRONG, Screen, bytes, width};
use super::{GREEN, RED, actions::Action, datetime, files, safe};
use crate::protocol::share::Record;
use crate::tui::app::share::Kind;
use crate::tui::app::share::{Mode, Panel};
use cloud139::share::Status;
use crossterm::event::KeyCode;
use ratatui::style::Color;
use std::collections::HashMap;

impl Screen<'_, '_> {
    pub(super) fn share(&mut self, area: Rect, p: &mut Panel, kinds: &HashMap<String, Kind>) {
        if p.mode == Mode::Settings {
            self.share_settings(area, p);
            return;
        }
        if p.mode == Mode::Detail {
            self.share_detail(area, p, kinds);
            return;
        }
        let gap = 1 + self.row_gap;
        let (width_limit, height_limit) = match p.mode {
            Mode::Input | Mode::Code => (68, 12),
            Mode::File => (84, 20),
            Mode::Cancel if p.cancel.len() <= 3 => (84, 10 + 5 * gap),
            _ => (104, 32),
        };
        let w = area.width.saturating_sub(4).min(width_limit);
        let mut labels = vec![];
        let h = area.height.saturating_sub(3).min(height_limit);
        let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
        let first_row = 4;
        let title = match p.mode {
            Mode::Settings => unreachable!(),
            Mode::Sent => return,
            Mode::Detail => "分享详情",
            Mode::Cancel => "确认删除分享",
            Mode::Input => "打开分享链接",
            Mode::Code => "输入提取码",
            Mode::Folder => "查看分享",
            Mode::File => "文件详情",
            Mode::Report => "分享结果",
        };
        self.modal(rect, title, false);
        let feedback = self.share_buttons(rect, p);
        let list_end = feedback.y - rect.y;
        let row = |i| Rect::new(rect.x + 3, rect.y + i, w - 6, 1);
        let mut header = String::new();
        match p.mode {
            Mode::Sent => return,
            Mode::Detail | Mode::Settings => unreachable!(),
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
                let field = row(first_row);
                if p.pending.is_none() {
                    self.hit(field, Hit::Input);
                }
                let focused = p.pending.is_none() && p.focus.is_none();
                if p.mode == Mode::Input {
                    header = "粘贴官方分享链接或一段分享文案".into();
                    self.text_input(field, &p.input, p.input.len(), focused);
                } else {
                    header = "输入四位提取码".into();
                    self.masked_input(field, &p.code, p.code.len(), focused);
                }
            }
            Mode::Folder => return self.shared_folder(rect, feedback, p),
            Mode::File => {
                let Some(file) = p.folder.nodes.get(p.folder.index) else {
                    return;
                };
                header = p.folder.title.clone();
                labels = vec![
                    format!("名称      {}", file.name),
                    format!("所在目录  {}", p.folder.path),
                    format!(
                        "大小      {}",
                        file.size.map(bytes).unwrap_or_else(|| "未知".into())
                    ),
                    format!("修改时间  {}", absolute(file.modified)),
                    format!("有效期    {}", folder::validity(&p.folder)),
                ];
            }
            Mode::Report => labels.clone_from(&p.report),
        }
        {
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
        let n = usize::from((list_end - first_row).div_ceil(gap));
        let first = (p.cursor() + 1).saturating_sub(n);
        for (i, text) in labels.iter().enumerate().skip(first).take(n) {
            let area = row(first_row + (i - first) as u16 * gap);
            self.text(area, text, FG);
        }
    }

    fn share_buttons(&mut self, rect: Rect, p: &Panel) -> Rect {
        let body = Rect::new(rect.x + 3, rect.y + 2, rect.width - 6, rect.height - 4);
        let buttons: Vec<_> = p
            .buttons()
            .into_iter()
            .map(|(code, key, label)| {
                Action::new(key, label, Hit::Key(code)).danger(
                    code == KeyCode::Delete
                        || (p.mode == Mode::Cancel && code == KeyCode::Char('y')),
                )
            })
            .collect();
        let feedback = self.actions(
            body,
            &buttons,
            if p.pending.is_none() { p.focus } else { None },
        );
        if let Some(notice) = &p.copy_notice {
            self.notice(feedback, notice);
        } else if p.browsing() && !p.saving.is_empty() && p.status.is_empty() {
            self.text(feedback, "正在转存，可继续浏览…", GOLD);
        } else if p.mode == Mode::File && p.status.is_empty() {
            self.text(feedback, "暂不支持在线预览，可下载后查看", GRAY);
        } else {
            let color = if p.pending.is_some() || p.mode == Mode::Report {
                GOLD
            } else {
                RED
            };
            self.text(feedback, &p.status, color);
        }
        feedback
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
