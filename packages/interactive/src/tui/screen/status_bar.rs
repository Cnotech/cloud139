use super::{App, GOLD, GRAY, GREEN, Hit, Page, Screen, Status, safe, width};
use crate::protocol::Operation;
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
        let gap = if app.wide { 3 } else { 2 };
        let mut right = area.right() - 2;
        for (code, label) in [('q', "q 离开"), ('?', "? 帮助")] {
            if right < width(label) + 2 {
                break;
            }
            right -= width(label);
            self.button(
                Rect::new(right, y, width(label), 1),
                label,
                Hit::Key(KeyCode::Char(code)),
                false,
            );
            right = right.saturating_sub(gap);
        }
        let mut actions = Vec::new();
        if app.ready() && !app.small {
            if !app.wide {
                actions.push(('m', "m 菜单".to_owned()));
            }
            let mut uploads = 0;
            let mut downloads = 0;
            for task in app
                .tasks
                .iter()
                .filter(|task| matches!(task.status, Status::Waiting | Status::Running))
            {
                match task.op {
                    Operation::Upload => uploads += 1,
                    Operation::Download => downloads += 1,
                    _ => {}
                }
            }
            // 只有当前页包含所有活动项时，才可按方向拆分全局计数。
            let count = active(app);
            if uploads + downloads == count {
                actions.push(('2', format!("↑ 上传 {uploads}")));
                actions.push(('2', format!("↓ 下载 {downloads}")));
            } else {
                actions.push(('2', format!("传输 {count}")));
            }
            let issues: usize = app.rules.iter().map(|rule| rule.issues).sum();
            let sync = if issues > 0 {
                format!("! 同步待处理 {issues}")
            } else if app.rules.is_empty() {
                "同步 0".into()
            } else if app.rules.iter().all(|rule| rule.paused) {
                "同步已暂停".into()
            } else {
                format!(
                    "同步已启用 {}",
                    app.rules.iter().filter(|r| !r.paused).count()
                )
            };
            actions.push(('3', sync));
        }
        let mut x = 2;
        let peer = safe(&app.peer);
        let needed = actions.iter().map(|(_, s)| width(s) + gap).sum::<u16>();
        let mut notice = Rect::new(2, bottom, area.width - 4, 1);
        if !peer.is_empty() {
            let inline = width(&peer).saturating_add(4 + needed + gap) <= right;
            let row = if inline { y } else { bottom };
            let dot = if app.connected { "●" } else { "○" };
            self.text(
                Rect::new(x, row, 1, 1),
                dot,
                if app.connected { GREEN } else { GRAY },
            );
            self.text(
                Rect::new(x + 2, row, area.width.saturating_sub(6), 1),
                &peer,
                GRAY,
            );
            if inline {
                x += width(&peer) + 2 + gap;
            } else {
                notice.y = y.saturating_sub(1);
            }
        }
        for (key, label) in actions {
            let w = width(&label);
            if x + w > right {
                break;
            }
            let rect = Rect::new(x, y, w, 1);
            self.button(
                rect,
                &label,
                Hit::Key(KeyCode::Char(key)),
                key == 'm' && app.nav,
            );
            if label.starts_with('!') {
                self.text(rect, &label, GOLD);
            }
            x += w + gap;
        }
        if app.ready() && !app.small {
            let hint = if app.nav {
                "↑↓ 切页   → / Enter 聚焦内容"
            } else if app.tools.is_some() {
                "←→ 切换  Enter 执行"
            } else {
                match app.page {
                    Page::Files => "← 导航   Space 选择   Enter 打开",
                    Page::Transfers => "↑↓ 移动   Enter 详情   Tab 操作",
                    Page::Trash => "↑↓ 移动   Tab 操作",
                    Page::Sync => "↑↓ 移动   Enter 查看",
                    Page::Settings => "↑↓ 移动   Enter 修改",
                }
            };
            if x + width(hint) <= right {
                self.right(right, y, hint, GRAY);
            }
        }
        // 列表错误只属于当前视图，返回上一级或重试时立即撤下。
        let error = match app.page {
            Page::Files => app.files.error.as_deref(),
            Page::Trash => app.trash.error.as_deref(),
            _ => None,
        }
        .filter(|_| app.ready() && app.dialogs.is_empty());
        let message = error.unwrap_or(&app.message);
        if !message.is_empty() && area.height >= 3 {
            self.text(notice, message, if app.ready() { GRAY } else { GOLD });
        }
    }
}
