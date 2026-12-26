use super::super::app::NoticeKind;
use super::{App, GOLD, GRAY, Hit, Page, RED, STRONG, Screen, Status, width};
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

pub(super) fn active(app: &App) -> usize {
    (app.totals.waiting + app.totals.running).max(
        app.tasks
            .iter()
            .filter(|task| matches!(task.status, Status::Waiting | Status::Running))
            .count(),
    )
}

impl Screen<'_, '_> {
    pub(super) fn status(&mut self, area: Rect, app: &App) {
        if area.height == 0 || area.width < 5 {
            return;
        }
        let bottom = area.bottom() - 1;
        let y = bottom.saturating_sub(1);
        if !app.dialogs.is_empty() || app.ready() && !app.wide && app.nav {
            return;
        }
        let mut right = area.right() - 2;
        for (code, label) in [('q', "q 退出"), ('?', "? 帮助")] {
            if code == 'q' && app.ready() && app.page == Page::Settings {
                continue;
            }
            let w = width(label);
            if right < w + 2 {
                break;
            }
            right -= w;
            self.button(
                Rect::new(right, y, w, 1),
                label,
                Hit::Key(KeyCode::Char(code)),
                false,
            );
            right = right.saturating_sub(2);
        }
        if app.ready() && !app.small {
            let mut x = 2;
            if !app.wide {
                let (key, label) = if app.page == Page::Files {
                    (KeyCode::Left, "← 菜单")
                } else {
                    (KeyCode::Char('m'), "m 菜单")
                };
                x += self.button(Rect::new(x, y, 7, 1), label, Hit::Key(key), false) + 2;
            }
            if app.nav {
                self.text(
                    Rect::new(x, y, right - x, 1),
                    "↑↓ 切页   → / Enter 聚焦内容",
                    GRAY,
                );
            } else {
                let tools = app.toolbar();
                let checked = match app.page {
                    Page::Files => app.files.checked.len(),
                    Page::Trash => app.trash.checked.len(),
                    _ => 0,
                };
                let labels: Vec<_> = tools
                    .iter()
                    .map(|(key, label)| {
                        if checked > 0 && matches!(key, KeyCode::Char('r' | 'd') | KeyCode::Delete)
                        {
                            format!("{label} {checked} 项")
                        } else {
                            label.to_string()
                        }
                    })
                    .collect();
                let total = labels.iter().map(|s| width(s)).sum::<u16>();
                let gap = (right - x)
                    .saturating_sub(total)
                    .checked_div((labels.len() as u16).saturating_sub(1))
                    .unwrap_or(3)
                    .clamp(1, 3);
                let mut start = 0;
                // 最窄窗口中优先完整展示当前聚焦的操作，Tab 仍可访问全部按键。
                if let Some(index) = app.tools.filter(|i| *i < labels.len()) {
                    let mut used = width(&labels[index]);
                    start = index;
                    while start > 0 && used + gap + width(&labels[start - 1]) <= right - x {
                        start -= 1;
                        used += gap + width(&labels[start]);
                    }
                }
                for (i, ((key, _), label)) in
                    tools.iter().zip(labels.iter()).enumerate().skip(start)
                {
                    let w = width(label);
                    if x + w > right {
                        break;
                    }
                    let r = Rect::new(x, y, w, 1);
                    let focused = app.tools == Some(i);
                    if focused {
                        self.highlight(r);
                    }
                    let color = if matches!(key, KeyCode::Delete | KeyCode::Char('x')) {
                        RED
                    } else if focused {
                        STRONG
                    } else {
                        super::FG
                    };
                    self.text(r, label, color);
                    if !focused
                        && color != RED
                        && let Some((key, _)) = label.split_once(' ')
                    {
                        self.text(r, key, GRAY);
                    }
                    self.hit(r, Hit::Key(*key));
                    x += w + gap;
                }
            }
        }
        let mut line = Rect::new(2, bottom, area.width - 4, 1);
        if app.ready() && !app.small && !app.totals.background.is_empty() {
            let label = format!("F8 后台操作 {}", app.totals.background.len());
            let w = width(&label);
            self.button(
                Rect::new(line.right() - w, bottom, w, 1),
                &label,
                Hit::Key(KeyCode::F(8)),
                false,
            );
            line.width = line.width.saturating_sub(w + 2);
        }
        let feedback = app.background_notice.as_ref().map(|f| &f.notice);
        let urgent = feedback.filter(|n| n.kind != NoticeKind::Success);
        if !app.ready() && !app.message.is_empty() {
            self.text(line, &format!("⚠ {}", app.message), GOLD);
        } else if let Some(notice) = app
            .notice
            .as_ref()
            .filter(|n| n.kind != NoticeKind::Success)
        {
            self.notice(line, notice);
        } else if let Some(notice) = urgent {
            self.notice(line, notice);
            self.hit(line, Hit::Key(KeyCode::F(8)));
        } else if app.ready()
            && match app.page {
                Page::Files => app.files.refreshing(),
                Page::Trash => app.trash.refreshing(),
                _ => false,
            }
        {
            self.text(line, "正在刷新…", GRAY);
        } else if let Some(notice) = &app.notice {
            self.notice(line, notice);
        } else if let Some(notice) = feedback {
            self.notice(line, notice);
            self.hit(line, Hit::Key(KeyCode::F(8)));
        } else if let Some(progress) = app.background_progress() {
            self.text(line, &progress, STRONG);
            self.hit(line, Hit::Key(KeyCode::F(8)));
        }
    }
    pub(super) fn notice(&mut self, line: Rect, notice: &super::super::app::Notice) {
        let (icon, color) = match notice.kind {
            NoticeKind::Success => ("✓", super::GREEN),
            NoticeKind::Warning => ("!", GOLD),
            NoticeKind::Error => ("×", RED),
        };
        self.text(line, &format!("{icon} {}", notice.text), color);
    }
}
