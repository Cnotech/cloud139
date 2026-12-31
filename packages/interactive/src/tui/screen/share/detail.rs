use super::*;
use crate::protocol::share::Source;
use ratatui::text::{Line, Span};

const LABEL: u16 = 16;

fn created(time: Option<i64>, now: i64) -> String {
    match time.map(|t| now.saturating_sub(t)) {
        None => "未知".into(),
        Some(n) if n < 0 => "时间偏差".into(),
        Some(0..60) => "刚刚".into(),
        Some(n) => format!("{}前", duration(n as u64)),
    }
}

impl Screen<'_, '_> {
    fn share_field(
        &self,
        label: &str,
        text: &str,
        color: Color,
        time: Option<i64>,
    ) -> Line<'static> {
        let mut line = Line::from(vec![
            Span::styled(label.to_owned(), self.style(GRAY)),
            Span::raw(" ".repeat((LABEL - width(label)).into())),
            Span::styled(text.to_owned(), self.style(color)),
        ]);
        if let Some(t) = time {
            line.push_span(Span::styled(
                format!("（{} UTC+8）", absolute(Some(t))),
                self.style(GRAY),
            ));
        }
        line
    }

    pub(super) fn share_detail(
        &mut self,
        area: Rect,
        p: &mut Panel,
        kinds: &HashMap<String, Kind>,
    ) {
        let now = chrono::Utc::now().timestamp();
        p.expire_detail(now);
        let Some(detail) = p.detail.as_ref() else {
            return;
        };
        let w = 76.min(area.width - 4);
        let inner = w - 6;
        let values = inner - LABEL;
        let mut lines = Vec::new();
        let mut badge = None;
        let mut unavailable = None;
        match &detail.source {
            Source::Created {
                count,
                days,
                expires_at,
                ..
            } => {
                lines.push(Line::styled(
                    format!("✓ 已成功分享 {count} 项"),
                    self.style(GREEN),
                ));
                lines.push(Line::default());
                let (text, ink) = if let Some(end) = expires_at {
                    if *end <= now {
                        unavailable = Some("分享已过期，原链接不可用。");
                    }
                    expiry(*end, now)
                } else {
                    (days.map_or("长期有效".into(), |n| format!("{n} 天")), FG)
                };
                lines.push(self.share_field("有效期", &text, ink, *expires_at));
            }
            Source::Sent {
                record,
                views,
                downloads,
                saves,
            } => {
                let status = record.status_at(now);
                badge = Some(status_label(status));
                unavailable = match status {
                    Status::Invalid => Some("分享已失效，原链接不可用。"),
                    Status::Expired => Some("分享已过期，原链接不可用。"),
                    _ => None,
                };
                let prefix = if self.emoji {
                    format!("{} ", icon(record, kinds))
                } else {
                    String::new()
                };
                let name = safe(&record.name);
                for (i, part) in files::wrapped(&name, inner - width(&prefix) - 8)
                    .into_iter()
                    .enumerate()
                {
                    let start = if i == 0 {
                        prefix.clone()
                    } else {
                        " ".repeat(width(&prefix).into())
                    };
                    lines.push(Line::styled(format!("{start}{part}"), self.style(STRONG)));
                }
                lines.push(Line::default());
                lines.push(self.share_field(
                    "创建时间",
                    &created(record.created_at, now),
                    FG,
                    record.created_at,
                ));
                let (text, ink) = validity(record, now);
                if status != Status::Invalid || record.expires_at.is_some() {
                    let text = if status == Status::Invalid {
                        "原定".into()
                    } else {
                        text
                    };
                    lines.push(self.share_field("到期时间", &text, ink, record.expires_at));
                }
                let counts = [("浏览", views), ("下载", downloads), ("转存", saves)]
                    .into_iter()
                    .filter_map(|(label, count)| count.map(|n| format!("{label} {n}")))
                    .collect::<Vec<_>>()
                    .join("    ");
                if !counts.is_empty() {
                    lines.push(Line::default());
                    for (i, part) in files::wrapped(&counts, values).into_iter().enumerate() {
                        lines.push(self.share_field(
                            if i == 0 { "访问统计" } else { "" },
                            part,
                            FG,
                            None,
                        ));
                    }
                }
            }
        }
        lines.push(Line::default());
        if let Some(reason) = unavailable {
            lines.push(Line::styled(reason, self.style(GOLD)));
        } else if let Some(url) = &detail.url {
            for (i, part) in files::wrapped(&safe(url), values).into_iter().enumerate() {
                lines.push(self.share_field(if i == 0 { "分享链接" } else { "" }, part, FG, None));
            }
            let method = match detail.no_code {
                Some(true) => "无需提取码",
                Some(false) => "需要提取码",
                None => "未知",
            };
            lines.push(self.share_field("提取方式", method, FG, None));
            if let Some(code) = &detail.code {
                lines.push(self.share_field("提取码", &safe(code), FG, None));
            } else if detail.no_code == Some(false) {
                lines.push(self.share_field("提取码", "未获取到提取码", GOLD, None));
            }
        } else {
            lines.push(Line::styled("云端未提供可用链接。", self.style(GRAY)));
        }

        // 固定底部回执和操作栏，窄屏长链接只滚动正文。
        let h = (lines.len() + 7).min(usize::from(area.height - 2)) as u16;
        let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
        self.modal(rect, "分享详情", false);
        let row = |y| Rect::new(rect.x + 3, y, inner, 1);
        let visible = usize::from(h - 7);
        let max = lines.len() - visible;
        p.text_rows = max + 1;
        p.scroll = p.scroll.min(max);
        for (i, line) in lines.into_iter().skip(p.scroll).take(visible).enumerate() {
            self.line(row(rect.y + 2 + i as u16), line);
        }
        if p.scroll == 0
            && let Some((label, color)) = badge
        {
            self.right(rect.right() - 3, rect.y + 2, label, color);
        }
        if max > 0 {
            self.right(
                rect.right() - 3,
                rect.bottom() - 5,
                &format!("↑↓ {}/{}", p.scroll + 1, max + 1),
                GRAY,
            );
        }
        let feedback = row(rect.bottom() - 4);
        if let Some(notice) = &p.copy_notice {
            self.notice(feedback, notice);
        } else {
            self.text(feedback, &p.status, GOLD);
        }
        self.share_buttons(rect, p);
    }
}
