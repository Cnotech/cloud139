use super::{
    App, Dialog, Draft, Field, PickPurpose, Request, RuleSpec, View,
    input::{move_focus, movement},
    service_parent,
    service_path::service_name,
};
use crate::{
    protocol::{Operation, Write},
    sync::{Exclusions, MAC, REGEX, WINDOWS},
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};

pub(in crate::tui) struct RuleEditor {
    pub rule: RuleSpec,
    pub section: usize,
    pub row: Option<usize>,
    pub button: Option<usize>,
}
impl RuleEditor {
    pub const STABILITY: [u32; 7] = [0, 10, 30, 60, 120, 300, 600];
    pub const TIMES: [u32; 6] = [5, 15, 30, 60, 360, 1440];
    pub fn patterns(&self) -> impl Iterator<Item = (usize, &str)> {
        self.rule
            .excludes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (!matches!(s.as_str(), MAC | WINDOWS)).then_some((i, s.as_str())))
    }
    pub fn count(&self) -> usize {
        match self.section {
            0 => 4,
            1 => Self::TIMES.len() + 1,
            2 => Self::STABILITY.len() + 1,
            _ => 4 + self.patterns().count(),
        }
    }
    pub fn removable(&self) -> bool {
        self.section == 3 && self.row.is_some_and(|i| i >= 2 && i < self.count() - 2)
    }
}

fn rule_name(rule: &RuleSpec, rules: &[crate::protocol::Rule]) -> String {
    let local = service_parent(&rule.local).map(|_| service_name(&rule.local));
    let cloud = service_parent(&rule.cloud).map(|_| service_name(&rule.cloud));
    let base = if rule.upload {
        local.or(cloud).unwrap_or("本地到云端")
    } else {
        cloud.or(local).unwrap_or("云端到本地")
    };
    let taken: std::collections::HashSet<_> = rules.iter().map(|r| r.spec.name.as_str()).collect();
    let mut name = base.to_owned();
    let mut n = 2;
    while taken.contains(name.as_str()) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

impl App {
    pub(super) fn preview_rule(&mut self, mut rule: RuleSpec) {
        if !self.manual_rule_name {
            rule.name = rule_name(&rule, &self.rules);
        }
        let target = if rule.upload {
            rule.cloud.clone()
        } else {
            rule.local.clone()
        };
        self.prepare(Draft {
            op: Operation::Sync(rule),
            target,
            sources: vec![],
        });
    }
    pub(super) fn open_advanced(&mut self) {
        let draft = match self.dialogs.last() {
            Some(Dialog::Review { draft, .. }) => draft,
            Some(Dialog::Checking(check)) => &check.draft,
            _ => return,
        };
        let Operation::Sync(rule) = &draft.op else {
            return;
        };
        self.dialogs.push(Dialog::Advanced(Box::new(RuleEditor {
            rule: rule.clone(),
            section: 0,
            row: None,
            button: None,
        })));
    }
    pub(super) fn create_rule(&mut self) {
        if let Some(Dialog::Review {
            draft:
                Draft {
                    op: Operation::Sync(rule),
                    ..
                },
            plan,
            decisions,
            loading: None,
            conflict_task: None,
            ..
        }) = self.dialogs.last()
            && self.dialog_error.is_none()
        {
            self.write(Write::CreateRule {
                plan: plan.id.clone(),
                decisions: decisions.clone(),
                name: rule.name.clone(),
                interval_minutes: rule.interval_minutes,
            });
        }
    }
    pub(super) fn update_rule(&mut self, mut rule: RuleSpec) {
        let [.., parent, Dialog::Advanced(editor)] = self.dialogs.as_mut_slice() else {
            return;
        };
        if !self.manual_rule_name {
            rule.name = rule_name(&rule, &self.rules);
        }
        let old = &editor.rule;
        let scan = old.local != rule.local
            || old.cloud != rule.cloud
            || old.upload != rule.upload
            || old.stable_for != rule.stable_for
            || old.excludes != rule.excludes;
        editor.rule = rule.clone();
        editor.button = None;
        let target = if rule.upload {
            rule.cloud.clone()
        } else {
            rule.local.clone()
        };
        let draft = Draft {
            op: Operation::Sync(rule),
            target,
            sources: vec![],
        };
        self.message.clear();
        if !scan {
            match parent {
                Dialog::Checking(c) => c.draft = draft,
                Dialog::Review { draft: d, .. } => *d = draft,
                _ => {}
            }
            return;
        }
        // 替换扫描期间等待服务端的取消回执。旧结果无法变成新范围的可提交计划。
        match parent {
            Dialog::Review { plan, .. } => self.outgoing.push(Request::Discard(plan.id.clone())),
            Dialog::Checking(c) if c.error.is_none() && !self.cancelling => {
                self.cancelling = true;
                self.outgoing.push(Request::CancelPrepare);
            }
            _ => {}
        }
        self.dialog_error = None;
        *parent = Dialog::Checking(Box::new(super::Check {
            draft: draft.clone(),
            conflict: None,
            error: None,
            verifying: None,
            review_only: true,
        }));
        if !self.cancelling {
            self.outgoing.push(Request::Prepare(draft));
        }
    }

    pub(super) fn save_rule_field(&mut self, field: Field, value: String) {
        let Some(Dialog::Advanced(editor)) = self.dialogs.last() else {
            return;
        };
        let mut rule = editor.rule.clone();
        match field {
            Field::RuleName => {
                if value.is_empty() {
                    self.text_input("规则名称", field, value);
                    self.message = "请输入规则名称".into();
                    return;
                }
                self.manual_rule_name = true;
                rule.name = value;
            }
            Field::RuleStability => {
                let Some(seconds) = value.parse::<u32>().ok().filter(|n| *n > 0) else {
                    self.text_input("文件稳定期（秒）", field, value);
                    self.message = "请输入正整数秒，停用请选「关闭」".into();
                    return;
                };
                rule.stable_for = seconds;
            }
            Field::RuleInterval => {
                let Some(minutes) = value.parse::<u32>().ok().filter(|n| *n > 0) else {
                    self.text_input("运行间隔（分钟）", field, value);
                    self.message = "请输入正整数分钟".into();
                    return;
                };
                rule.interval_minutes = minutes;
            }
            Field::RulePattern { index, regex } => {
                let pattern = if regex {
                    format!("{REGEX}{value}")
                } else {
                    value.clone()
                };
                let reserved = !regex
                    && (matches!(pattern.as_str(), MAC | WINDOWS) || pattern.starts_with(REGEX));
                if let Some(i) = index {
                    rule.excludes[i] = pattern;
                } else {
                    rule.excludes.push(pattern);
                }
                let result = Exclusions::new(&rule.excludes);
                if reserved || result.is_err() {
                    self.text_input(
                        if regex {
                            "正则表达式"
                        } else {
                            "通配符"
                        },
                        field,
                        value,
                    );
                    self.message = if reserved {
                        "请使用独立预设或正则入口".into()
                    } else {
                        result.err().unwrap().to_string()
                    };
                    return;
                }
            }
            _ => return,
        }
        self.update_rule(rule);
    }

    pub(super) fn advanced_key(&mut self, key: KeyEvent) {
        use KeyCode::*;
        let scanning = matches!(self.dialogs.iter().rev().nth(1),Some(Dialog::Checking(c)) if c.error.is_none());
        let Some(Dialog::Advanced(editor)) = self.dialogs.last_mut() else {
            return;
        };
        let remove = editor.removable();
        let buttons = 1 + usize::from(remove) + usize::from(!scanning);
        if move_focus(&mut editor.button, buttons, key) {
            return;
        }
        if let Some(delta) = movement(key.code) {
            editor.button = None;
            let count = editor.count();
            if let Some(row) = &mut editor.row {
                *row = row.saturating_add_signed(delta).min(count - 1);
            } else {
                editor.section = editor.section.saturating_add_signed(delta).min(3);
            }
            return;
        }
        if key.kind != KeyEventKind::Press || !key.modifiers.is_empty() {
            return;
        }
        let code = match (key.code, editor.button) {
            (Enter, Some(0)) => Esc,
            (Enter, Some(1)) if remove => Delete,
            (Enter, Some(_)) => F(9),
            _ => key.code,
        };
        match code {
            Esc => {
                self.close_dialog();
                return;
            }
            Left => {
                editor.row = None;
                return;
            }
            Right | Enter if editor.row.is_none() => {
                editor.row = Some(0);
                return;
            }
            F(9) => {
                let parent = self.dialogs.iter().rev().nth(1);
                if let Some(Dialog::Checking(c)) = parent {
                    if c.error.is_some() && !self.cancelling {
                        let editor = self.dialogs.pop().unwrap();
                        self.retry_check();
                        self.dialogs.push(editor);
                    }
                    return;
                }
                // 涉及冲突时回到清单逐项核对，避免在配置页盲目覆盖。
                let review = matches!(parent,Some(Dialog::Review{plan,..}) if plan.metrics.iter().any(|m|m.conflict)||plan.has_conflict_choices());
                self.close_dialog();
                if !review {
                    self.create_rule();
                }
                return;
            }
            Enter => {}
            Delete if remove => {}
            _ => return,
        }
        let Some(row) = editor.row else { return };
        let mut rule = editor.rule.clone();
        match (editor.section, row) {
            (0, 0) => self.text_input("规则名称", Field::RuleName, rule.name),
            (0, 1) => {
                rule.upload = !rule.upload;
                self.update_rule(rule);
            }
            (0, 2) => {
                let path = rule.local.clone();
                self.picker(PickPurpose::RuleLocal(rule), View::Local(path));
            }
            (0, _) => {
                let path = rule.cloud.clone();
                self.picker(PickPurpose::RuleCloud(rule), View::Directory(path));
            }
            (1, i) if i < RuleEditor::TIMES.len() => {
                rule.interval_minutes = RuleEditor::TIMES[i];
                self.update_rule(rule);
            }
            (1, _) => self.text_input(
                "运行间隔（分钟）",
                Field::RuleInterval,
                rule.interval_minutes.to_string(),
            ),
            (2, i) if i < RuleEditor::STABILITY.len() => {
                rule.stable_for = RuleEditor::STABILITY[i];
                self.update_rule(rule);
            }
            (2, _) => self.text_input(
                "文件稳定期（秒）",
                Field::RuleStability,
                rule.stable_for.to_string(),
            ),
            (_, 0 | 1) => {
                let preset = [MAC, WINDOWS][row];
                if rule.excludes.iter().any(|p| p == preset) {
                    rule.excludes.retain(|p| p != preset);
                } else {
                    rule.excludes.push(preset.into());
                }
                self.update_rule(rule);
            }
            _ => {
                let entry = editor.patterns().nth(row - 2);
                let index = entry.map(|(i, _)| i);
                if code == Delete
                    && let Some(i) = index
                {
                    rule.excludes.remove(i);
                    self.update_rule(rule);
                    return;
                }
                let regex = entry.map_or(row == editor.count() - 1, |(_, p)| p.starts_with(REGEX));
                let value = entry
                    .map_or("", |(_, v)| v.strip_prefix(REGEX).unwrap_or(v))
                    .to_owned();
                self.text_input(
                    if regex {
                        "正则表达式"
                    } else {
                        "通配符"
                    },
                    Field::RulePattern { index, regex },
                    value,
                );
            }
        }
    }
}

#[test]
fn source_names_fall_back_at_roots_and_use_first_free_number() {
    let mut spec = RuleSpec {
        name: String::new(),
        local: r"D:\资料".into(),
        cloud: "/照片".into(),
        upload: true,
        interval_minutes: 15,
        stable_for: 60,
        excludes: vec![],
    };
    let existing = |name: &str| crate::protocol::Rule {
        spec: RuleSpec {
            name: name.into(),
            ..spec.clone()
        },
        last_attempt: None,
        last_success: None,
        next_run: 0,
        issues: 0,
        breakdown: [0; 5],
        delayed: [0; 3],
        stable_at: None,
        last_error: None,
        id: String::new(),
        paused: false,
        detail: String::new(),
        revision: 1,
    };
    assert_eq!(
        rule_name(&spec, &[existing("资料"), existing("资料 (3)")]),
        "资料 (2)"
    );
    spec.upload = false;
    assert_eq!(rule_name(&spec, &[]), "照片");
    spec.cloud = "/".into();
    assert_eq!(rule_name(&spec, &[]), "资料");
    spec.local = r"D:\".into();
    assert_eq!(rule_name(&spec, &[]), "云端到本地");
}
