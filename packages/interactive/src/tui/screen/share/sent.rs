use super::*;

impl Screen<'_, '_> {
    pub(in crate::tui::screen) fn sent_shares(&mut self, area: Rect, app: &mut App) {
        let Some(panel) = &mut app.share else { return };
        if panel.records.is_empty() {
            let message = if panel.sent_status().is_empty() {
                "暂无发出的分享"
            } else {
                panel.sent_status()
            };
            self.center(area, message, GRAY);
            return;
        }
        let now = chrono::Utc::now().timestamp();
        let stride = 1 + self.row_gap;
        let header = area.y + 2;
        let first = header + stride;
        let left = area.x + 3;
        let right = area.right() - 3;
        let file = left + 6;
        let name_x = file + if self.emoji { 3 } else { 0 };
        let mut end = area.bottom() - 1;
        if !panel.sent_status().is_empty() {
            end -= 1;
            self.text(
                Rect::new(left, end, right - left, 1),
                panel.sent_status(),
                GOLD,
            );
        }
        let count = panel.records.len();
        let visible = (end - first).div_ceil(stride) as usize;
        panel.sent.fit(count, visible);
        let validity_end = right - 8;
        let room = validity_end - name_x;
        let current = panel.sent.index;
        let name = safe(&panel.records[current].name);
        if width(&name) > room {
            let lines = files::wrapped(&name, room).len().min((end - first).into()) as u16;
            panel
                .sent
                .fit(count, usize::from((end - first - lines) / stride) + 1);
        }

        // 同一视口按最长名称分配列宽。先让出创建时间，再让出有效期。
        let rows = panel
            .records
            .iter()
            .enumerate()
            .skip(panel.sent.top)
            .take(visible);
        let longest = rows
            .clone()
            .map(|(_, r)| width(&safe(&r.name)))
            .max()
            .unwrap_or(0);
        let validity_width = rows
            .clone()
            .map(|(_, r)| width(&validity(r, now).0))
            .max()
            .unwrap_or(0)
            .max(12)
            + 2;
        let show_expiry = longest.saturating_add(validity_width) <= room;
        let show_time = longest.saturating_add(validity_width + 18) <= room;
        let time_end = validity_end - validity_width;
        let name_width =
            room - if show_expiry { validity_width } else { 0 } - if show_time { 18 } else { 0 };
        self.text(Rect::new(file, header, name_width, 1), "名称", GRAY);
        if show_time {
            self.right(time_end, header, "创建时间 (UTC+8)", GRAY);
        }
        if show_expiry {
            self.right(validity_end, header, "有效期", GRAY);
        }
        self.right(right, header, "状态", GRAY);

        let focused = !app.nav && app.tools.is_none();
        let mut y = first;
        for (index, record) in rows {
            if y >= end {
                break;
            }
            let active = focused && current == index;
            let row = self.file_row(Rect::new(left - 1, y, right - left + 2, 1), index, active);
            self.file_prefix(
                row,
                panel.selected.contains(&record.id),
                icon(record, &app.share_kinds),
            );
            let ink = if active { FG } else { GRAY };
            if show_time {
                self.right(time_end, y, &absolute(record.created_at), ink);
            }
            if show_expiry {
                let (text, color) = validity(record, now);
                self.right(
                    validity_end,
                    y,
                    &text,
                    if color == FG { ink } else { color },
                );
            }
            let (state, color) = status_label(record.status_at(now));
            self.right(right, y, state, color);
            let line = Rect::new(
                name_x,
                y,
                name_width,
                if current == index { end - y } else { 1 },
            );
            y = self.file_name(row, line, &safe(&record.name), None, FG) + stride;
        }
    }
}
