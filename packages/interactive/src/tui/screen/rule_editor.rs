use super::{FG, GOLD, GRAY, Hit, RED, STRONG, Screen, actions::Action, details::interval};
use crate::{
    sync::{MAC, REGEX, WINDOWS},
    tui::app::{Dialog, RuleEditor},
};
use crossterm::event::KeyCode;
use ratatui::layout::Rect;

impl Screen<'_, '_> {
    pub(super) fn rule_editor(
        &mut self,
        area: Rect,
        editor: &RuleEditor,
        parent: Option<&Dialog>,
        local: bool,
        error: Option<&str>,
    ) {
        let rule = &editor.rule;
        let editing = editor.editing.is_some();
        let mut actions = vec![Action::new(
            "Esc",
            if editing { "取消" } else { "上一步" },
            Hit::Key(KeyCode::Esc),
        )];
        if editor.removable() {
            actions.push(Action::new("Del", "移除", Hit::Key(KeyCode::Delete)));
        }
        let (summary, ink, action) = match parent {
            Some(Dialog::Text { .. }) if editing => (
                format!(
                    "{} · 文件稳定期 {}",
                    interval(rule.interval_minutes),
                    super::details::stability(rule.stable_for)
                ),
                GRAY,
                "保存",
            ),
            Some(Dialog::Review {
                plan,
                decisions,
                draft,
                ..
            }) => {
                let conflict =
                    plan.metrics.iter().any(|m| m.conflict) || plan.has_conflict_choices();
                (
                    super::review::preview_summary(plan, decisions, &draft.op).0,
                    if conflict { GOLD } else { FG },
                    if editing && error.is_some() {
                        "重新检查"
                    } else if editing {
                        "保存"
                    } else if conflict {
                        "核对冲突"
                    } else {
                        "立即创建"
                    },
                )
            }
            Some(Dialog::Checking(check)) if check.error.is_some() => {
                (check.error.clone().unwrap(), RED, "重新检查")
            }
            _ => ("正在比较本地与云端目录…".into(), GOLD, ""),
        };
        if !action.is_empty() {
            actions.push(Action::new("F9", action, Hit::Key(KeyCode::F(9))));
        }
        let feedback = self.actions(area, &actions, editor.button);
        let divider = feedback.bottom();
        if !self.operation_feedback(feedback, error) {
            self.text(feedback, &summary, ink);
        }
        let (from, to) = super::rule_paths(rule);
        let room = (area.width - 4) / 2;
        self.tail_text(Rect::new(area.x, divider - 2, room, 1), &from, GRAY);
        self.text(Rect::new(area.x + room + 1, divider - 2, 2, 1), "→", GRAY);
        self.tail_text(
            Rect::new(area.x + room + 4, divider - 2, room, 1),
            &to,
            GRAY,
        );
        self.divider(area, divider - 3);
        let stride = 1 + self.row_gap;
        for (i, title) in ["基本设置", "运行计划", "文件稳定性", "排除规则"]
            .iter()
            .enumerate()
        {
            let row = Rect::new(area.x, area.y + i as u16 * stride, 13, 1);
            let selected = editor.section == i;
            if selected && editor.row.is_none() && editor.button.is_none() {
                self.highlight(row);
            }
            self.text(
                row,
                &format!("{} {title}", if selected { "›" } else { " " }),
                if selected { STRONG } else { GRAY },
            );
            self.hit(row, Hit::RuleMenu(i));
        }
        // 两行说明后留一行。隔行显示时借用顶部留白，让首项与左侧第二项同高。
        let mut options_y = if editor.section == 2 {
            area.y - self.row_gap
        } else {
            area.y
        };
        for y in options_y..divider - 3 {
            self.text(Rect::new(area.x + 14, y, 1, 1), "│", super::SOFT);
        }
        let host = if local { "本地" } else { "服务主机" };
        let rows: Vec<String> = match editor.section {
            0 => vec![
                format!("规则名称    {}", rule.name),
                format!(
                    "同步方向    {}",
                    if rule.upload {
                        format!("{host} → 个人云")
                    } else {
                        format!("个人云 → {host}")
                    }
                ),
                format!(
                    "{host}目录{}{}",
                    if local { "    " } else { "" },
                    cloud139::display_path(&rule.local)
                ),
                format!("云端目录    cloud:{}", rule.cloud),
            ],
            1 => {
                let mark = |yes| if yes { "✓" } else { " " };
                let mut rows: Vec<_> = RuleEditor::TIMES
                    .iter()
                    .map(|&t| format!("{} {}", mark(t == rule.interval_minutes), interval(t)))
                    .collect();
                rows.push(if RuleEditor::TIMES.contains(&rule.interval_minutes) {
                    "  自定义…".into()
                } else {
                    format!("✓ 自定义 · {}", interval(rule.interval_minutes))
                });
                rows
            }
            2 => {
                for line in [
                    "在文件持续一段时间未变更后再同步，",
                    "以避免将正在写入中不完整的文件同步到云端。",
                ] {
                    self.text(
                        Rect::new(area.x + 17, options_y, area.width - 17, 1),
                        line,
                        GRAY,
                    );
                    options_y += 1;
                }
                options_y += 1;
                let mut rows: Vec<_> = RuleEditor::STABILITY
                    .iter()
                    .map(|&value| {
                        let mark = if value == rule.stable_for { "✓" } else { " " };
                        let recommendation = if value == crate::protocol::default_stability() {
                            "（推荐）"
                        } else {
                            ""
                        };
                        format!(
                            "{mark} {}{recommendation}",
                            super::details::stability(value)
                        )
                    })
                    .collect();
                rows.push(if RuleEditor::STABILITY.contains(&rule.stable_for) {
                    "  自定义…".into()
                } else {
                    format!("✓ 自定义 · {} 秒", rule.stable_for)
                });
                rows
            }
            _ => {
                let mut rows: Vec<_> = [MAC, WINDOWS]
                    .iter()
                    .map(|key| {
                        format!(
                            "[{}] 过滤 {} 系统文件",
                            if rule.excludes.iter().any(|v| v == key) {
                                "x"
                            } else {
                                " "
                            },
                            key.trim_start_matches("system:")
                        )
                    })
                    .collect();
                rows.extend(editor.patterns().map(|(_, p)| match p.strip_prefix(REGEX) {
                    Some(expr) => format!("正则    {expr}"),
                    None => format!("通配符  {p}"),
                }));
                rows.extend(["+ 添加通配符".into(), "+ 添加正则表达式".into()]);
                rows
            }
        };
        let warning = editor.editing.as_ref().and_then(|(_, old)| {
            if !old.same_roots(rule) {
                Some("保存后重建同步基线，旧冲突处理和失败重试将失效")
            } else if old.excludes != rule.excludes {
                Some("排除范围已变更，旧冲突处理和失败重试将失效")
            } else {
                None
            }
        });
        if let Some(message) = warning {
            self.text(
                Rect::new(area.x + 17, divider - 4, area.width - 17, 1),
                message,
                GOLD,
            );
        }
        let capacity =
            (divider - 3 - options_y - u16::from(warning.is_some())).div_ceil(stride) as usize;
        let top = (editor.row.unwrap_or(0) + 1).saturating_sub(capacity);
        for (i, value) in rows.iter().enumerate().skip(top).take(capacity) {
            let row = Rect::new(
                area.x + 17,
                options_y + (i - top) as u16 * stride,
                area.width - 17,
                1,
            );
            let active = editor.row == Some(i) && editor.button.is_none();
            if active {
                self.highlight(row);
            }
            self.text(
                row,
                &format!("{} {value}", if active { "›" } else { " " }),
                if active { STRONG } else { FG },
            );
            self.hit(row, Hit::RuleField(i));
        }
    }
}
