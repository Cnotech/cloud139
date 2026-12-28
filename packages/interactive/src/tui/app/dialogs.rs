use super::{
    App, Choice, Content, Dialog, Draft, Field, Filter, Item, Page, PickPurpose, Quit, Request,
    ReviewAction, Status, View,
    paths::{cloud_parent, cloud_resolve},
};
use crate::protocol::{Action, Decision, Operation, Plan, Scope, Write};
use crossterm::event::KeyCode;

pub(super) enum ConflictSelection {
    Previous,
    Next,
    At(usize),
}

impl Plan {
    // 页内下标对应全量统计中的偏移位置。冲突取决于原始预览，不随用户的选择改变。
    pub(in crate::tui) fn is_conflict(&self, index: usize) -> bool {
        self.metrics.get(self.offset + index).map_or_else(
            || self.rows[index].decision == Decision::Skip,
            |metric| metric.conflict,
        )
    }

    pub(in crate::tui) fn can_change_conflict(&self, index: usize) -> bool {
        self.rows[index].choices.len() > 1 && self.is_conflict(index)
    }

    pub(in crate::tui) fn has_conflict_choices(&self) -> bool {
        (0..self.rows.len()).any(|index| self.can_change_conflict(index))
    }
}

impl ReviewAction {
    // 显示顺序、键盘焦点和鼠标命中共用同一份操作列表。
    pub(in crate::tui) fn buttons(
        draft: &Draft,
        conflict: bool,
        failed: bool,
        paging: bool,
    ) -> &'static [Self] {
        if paging {
            return &[Self::Cancel];
        }
        match (draft.op == Operation::Upload && !conflict, failed) {
            (true, false) => &[Self::Cancel, Self::Back, Self::Retarget, Self::Commit],
            (true, true) => &[Self::Cancel, Self::Back, Self::Recheck],
            (false, true) => &[Self::Cancel, Self::Recheck],
            (false, false) => &[Self::Cancel, Self::Commit],
        }
    }

    pub(in crate::tui) fn shortcut(self) -> (KeyCode, &'static str) {
        match self {
            Self::Cancel => Choice::Close.shortcut(),
            Self::Back => (KeyCode::Backspace, "退格"),
            Self::Retarget => (KeyCode::Char('t'), "t"),
            Self::Recheck => (KeyCode::Char('r'), "r"),
            Self::Commit => (KeyCode::Char('y'), "y"),
        }
    }
}

impl App {
    pub(super) fn text_input(&mut self, title: &'static str, field: Field, value: String) {
        self.message.clear();
        let at = value.len();
        self.dialogs.push(Dialog::Input {
            title,
            value,
            at,
            field,
            button: None,
        });
    }

    pub(super) fn dialog(
        &mut self,
        title: impl Into<String>,
        content: impl Into<super::Content>,
        buttons: Vec<(&'static str, Choice)>,
        danger: bool,
    ) {
        let content = content.into();
        debug_assert!(
            buttons.iter().enumerate().all(|(i, (_, choice))| {
                let code = choice.shortcut().0;
                buttons[..i]
                    .iter()
                    .all(|(_, other)| other.shortcut().0 != code)
            }),
            "同一弹窗内的按钮快捷键不能重复"
        );
        self.dialogs.push(Dialog::Text {
            notice: None,
            title: title.into(),
            content,
            scroll: 0,
            buttons,
            button: 0,
            danger,
        });
    }

    pub(super) fn close_dialog(&mut self) {
        if matches!(self.dialogs.last(), Some(Dialog::Login(login)) if login.committing) {
            return;
        }
        if let Some(Dialog::Picker(picker)) = self.dialogs.last_mut()
            && picker.chosen.take().is_some()
        {
            picker.button = None;
            return;
        }
        self.dialog_error = None;
        if self.ready() {
            self.message.clear();
        }
        match self.dialogs.pop() {
            Some(Dialog::Sort(_)) => self.sorting = None,
            Some(Dialog::Login(login)) if login.pending.is_some() => {
                self.outgoing.push(Request::LoginCancel);
            }
            Some(Dialog::Background(view)) if view.detail.is_some() => {
                self.outgoing.push(Request::BackgroundPage(None))
            }
            Some(Dialog::Review { plan, .. }) => self.outgoing.push(Request::Discard(plan.id)),
            Some(Dialog::Checking(check)) if check.error.is_none() => {
                self.cancelling = true;
                self.outgoing.push(Request::CancelPrepare);
                if self.dialogs.is_empty() {
                    self.notify(super::NoticeKind::Success, "已取消本次检查");
                }
            }
            _ => {}
        }
    }

    fn exit_activity(&self) -> Vec<String> {
        let count = |status| {
            self.tasks
                .iter()
                .filter(|task| task.status == status)
                .count()
        };
        let running = self.totals.running.max(count(Status::Running));
        let waiting = self.totals.waiting.max(count(Status::Waiting));
        let paused = self.totals.paused.max(count(Status::Paused));
        let rules = self.rules.iter().filter(|rule| !rule.paused).count();
        let background = self
            .totals
            .background
            .iter()
            .filter(|record| record.pending > 0)
            .count();
        if running + waiting + paused + rules + background == 0 {
            return Vec::new();
        }
        let mut activity = vec![
            format!("进行中 {running} 项，排队 {waiting} 项，已暂停 {paused} 项。"),
            format!("已启用 {rules} 条同步规则。"),
        ];
        if background > 0 {
            activity.push(format!("后台操作 {background} 个尚未结束。"));
        }
        activity
    }

    pub(super) fn request_exit(&mut self) {
        if !self.connected && !self.peer.is_empty() {
            self.quit = Some(Quit::Client);
            return;
        }
        let activity = self.exit_activity();
        if self.local {
            if activity.is_empty() {
                self.quit = Some(Quit::Server);
            } else {
                self.confirm_shutdown(activity);
            }
        } else {
            let mut lines = vec![
                format!("服务端  {}", self.peer),
                "仅退出客户端时，后台任务会继续运行。".into(),
            ];
            lines.extend(activity);
            self.dialog(
                "选择退出范围",
                lines,
                vec![
                    ("返回", Choice::Close),
                    ("仅退出客户端", Choice::ExitClient),
                    ("同时退出服务端", Choice::AskShutdown),
                ],
                false,
            );
            if let Some(Dialog::Text { button, .. }) = self.dialogs.last_mut() {
                *button = 1;
            }
        }
    }

    fn confirm_shutdown(&mut self, activity: Vec<String>) {
        let mut lines = vec![
            format!("服务端  {}", self.peer),
            "当前服务端的所有会话都会断开。".into(),
        ];
        if !activity.is_empty() {
            lines.extend(activity);
            lines.push("服务停止后，队列和同步将暂停。".into());
        }
        self.dialog(
            "同时退出服务端",
            lines,
            vec![("返回", Choice::Close), ("确认退出", Choice::Shutdown)],
            true,
        );
    }

    pub(super) fn activate(&mut self, index: usize) {
        match self.dialogs.last() {
            Some(Dialog::Files(_)) => self.activate_file(index),
            Some(Dialog::Sort(_)) => self.activate_sort(index),
            Some(Dialog::Text { buttons, .. }) => {
                if let Some((_, choice)) = buttons.get(index) {
                    let choice = choice.clone();
                    self.choose(choice);
                }
            }
            Some(Dialog::Review {
                loading,
                draft,
                conflict_task,
                plan,
                decisions,
                ..
            }) => match ReviewAction::buttons(
                draft,
                conflict_task.is_some(),
                self.dialog_error.is_some(),
                loading.is_some(),
            )
            .get(index)
            {
                Some(ReviewAction::Cancel) => self.close_dialog(),
                Some(ReviewAction::Back) => self.back_review(),
                Some(ReviewAction::Retarget) => self.retarget_review(),
                Some(ReviewAction::Recheck) => self.recheck_review(),
                Some(ReviewAction::Commit) => self.write(Write::Commit {
                    plan: plan.id.clone(),
                    decisions: decisions.clone(),
                }),
                None => {}
            },
            _ => {}
        }
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Close => self.close_dialog(),
            Choice::RuleRecord => self.rule_record(),
            Choice::CopyPath(path) => self.clipboard = Some(path),
            Choice::ExitClient => self.quit = Some(Quit::Client),
            Choice::AskShutdown => self.confirm_shutdown(self.exit_activity()),
            Choice::Shutdown => self.quit = Some(Quit::Server),
            Choice::Write(write) => self.write(write),
            Choice::Operation(op, items) => {
                self.close_dialog();
                self.operation(op, items);
            }
            other => {
                if !matches!(
                    other,
                    Choice::TaskTarget(_)
                        | Choice::TaskForget(_)
                        | Choice::Release(_)
                        | Choice::RuleDelete(_)
                        | Choice::FailedParent(_)
                ) {
                    self.close_dialog();
                }
                if matches!(other, Choice::RuleTasks(..))
                    && matches!(
                        self.dialogs.last(),
                        Some(Dialog::Text {
                            content: Content::Rule(_),
                            ..
                        })
                    )
                {
                    self.close_dialog();
                }
                self.special_choice(other);
            }
        }
    }

    pub(super) fn input_submit(&mut self) {
        let Some(Dialog::Input { value, field, .. }) = self.dialogs.last() else {
            return;
        };
        let value = value.trim().to_string();
        let field = field.clone();
        if !matches!(field, Field::Name(_) | Field::Parallel | Field::UploadPath) {
            self.dialogs.pop();
        }
        match field {
            Field::Path => {
                let path = cloud_resolve(&self.cwd_cloud(), &value);
                self.navigate(View::Directory(path), None);
            }
            Field::Search { scoped } => {
                if value.is_empty() {
                    self.text_input("搜索关键词", Field::Search { scoped }, value);
                    self.message = "请输入搜索关键词".into();
                } else {
                    let path = if scoped { self.cwd_cloud() } else { "/".into() };
                    self.navigate(
                        View::Search {
                            path,
                            keyword: value,
                        },
                        None,
                    );
                }
            }
            Field::PickerPath => self.picker_locate(&value),
            Field::UploadPath => self.upload_paths(false),
            Field::Name(mut draft) => {
                if !valid_name(&value) {
                    self.message = "请输入单个名称，不能包含路径分隔符".into();
                } else if draft.op == Operation::Rename {
                    self.submit_rename(draft, value);
                } else {
                    draft.target = cloud_resolve(&draft.target, &value);
                    self.prepare(draft);
                }
            }
            Field::Parallel => match value.parse::<u8>() {
                Ok(limit) if (1..=16).contains(&limit) => self.write(Write::SetLimit {
                    limit,
                    revision: self.revision,
                }),
                _ => {
                    self.message = "请输入 1–16 的整数".into();
                }
            },
            Field::RuleName(mut rule) => {
                if value.is_empty() {
                    self.text_input("规则名称", Field::RuleName(rule), value);
                    self.message = "请输入规则名称".into();
                } else {
                    rule.name = value;
                    self.text_input("运行间隔（分钟）", Field::RuleInterval(rule), "15".into());
                }
            }
            Field::RuleInterval(mut rule) => match value.parse::<u32>() {
                Ok(minutes) if minutes > 0 => {
                    rule.interval_minutes = minutes;
                    self.text_input(
                        "排除项（每行一项，可留空）",
                        Field::RuleExcludes(rule),
                        String::new(),
                    );
                }
                _ => {
                    self.text_input("运行间隔（分钟）", Field::RuleInterval(rule), value);
                    self.message = "请输入正整数分钟".into();
                }
            },
            Field::RuleExcludes(mut rule) => {
                rule.excludes = value
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect();
                self.picker(
                    PickPurpose::RuleLocal(rule),
                    View::Local(self.initial_local()),
                );
            }
            Field::DecisionName { row } => {
                if !valid_name(&value) {
                    self.text_input("输入另存名称", Field::DecisionName { row }, value);
                    self.message = "请输入单个名称，不能包含路径分隔符".into();
                } else if let Some(Dialog::Review {
                    decisions, summary, ..
                }) = self.dialogs.last_mut()
                    && let Some(decision) = decisions.get_mut(row)
                {
                    *decision = Decision::Rename(value);
                    *summary = None;
                }
            }
        }
    }

    fn submit_rename(&mut self, mut draft: Draft, name: String) {
        let [source] = draft.sources.as_slice() else {
            self.notify(super::NoticeKind::Warning, "重命名只支持一个条目");
            return;
        };
        if source.name == name {
            self.close_dialog();
            self.notify(super::NoticeKind::Warning, "名称相同，无需重命名");
            return;
        }
        // 搜索结果需先定位真实 ID，已知同名项保留冲突选择。
        let target = cloud_resolve(&cloud_parent(&source.path), &name);
        if source.id.starts_with("search:")
            || self.files.items.iter().any(|item| item.path == target)
        {
            draft.target = name;
            self.prepare(draft);
        } else {
            self.write(Write::Rename {
                source: draft.sources.remove(0),
                name,
            });
        }
    }

    pub(super) fn operation(&mut self, op: Operation, sources: Vec<Item>) {
        if !self.ready() {
            return;
        }
        if op != Operation::Mkdir
            && (sources.is_empty()
                || sources
                    .iter()
                    .any(|source| source.id.is_empty() || source.path == "/"))
        {
            self.notify(super::NoticeKind::Warning, "请先选择可唯一定位的条目");
            return;
        }
        let mut draft = Draft {
            op,
            sources,
            target: self.cwd_cloud(),
        };
        match draft.op {
            Operation::Mkdir | Operation::Rename => {
                let name = if draft.op == Operation::Rename {
                    draft.sources[0].name.clone()
                } else {
                    String::new()
                };
                self.text_input("输入名称", Field::Name(draft), name);
            }
            Operation::Copy | Operation::Move => {
                self.picker(PickPurpose::Draft(draft), View::Directory("/".into()))
            }
            Operation::Download => {
                self.picker(
                    PickPurpose::Draft(draft),
                    View::Local(self.download_dir().to_owned()),
                );
            }
            Operation::Restore | Operation::Purge => {
                draft.target.clear();
                self.prepare(draft);
            }
            _ => self.prepare(draft),
        }
    }

    pub(super) fn preview_more(&mut self) {
        if self.dialog_error.is_some() {
            return;
        }
        let Some(Dialog::Review {
            plan,
            loading,
            button,
            ..
        }) = self.dialogs.last_mut()
        else {
            return;
        };
        let offset = plan.rows.len();
        if loading.is_none() && offset < plan.metrics.len() {
            *loading = Some(offset);
            *button = 0;
            self.outgoing.push(Request::PreviewPage {
                plan: plan.id.clone(),
                offset,
            });
        }
    }

    pub(super) fn review_decision(&mut self, selection: ConflictSelection) {
        let Some(Dialog::Review {
            draft,
            plan,
            decisions,
            summary,
            cursor,
            button,
            ..
        }) = self.dialogs.last_mut()
        else {
            return;
        };
        let index = cursor.index;
        let Some(row) = plan.rows.get(index) else {
            return;
        };
        // 空格和双击共用此入口。回收站操作的范围只能在原列表调整。
        if matches!(
            draft.op,
            Operation::Remove | Operation::Restore | Operation::Purge
        ) || !plan.can_change_conflict(index)
        {
            return;
        }
        let index = index + plan.offset;
        let current = &decisions[index];
        let position = row
            .choices
            .iter()
            .position(|choice| std::mem::discriminant(choice) == std::mem::discriminant(current));
        let choice = match selection {
            ConflictSelection::At(i) => row.choices.get(i),
            ConflictSelection::Previous => position
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| row.choices.get(i))
                .or_else(|| row.choices.last()),
            ConflictSelection::Next => position
                .and_then(|i| row.choices.get(i + 1))
                .or_else(|| row.choices.first()),
        };
        if choice.is_some() {
            *button = 0;
        }
        match choice.cloned() {
            Some(Decision::Rename(_)) => {
                let name = row.source.name.clone();
                self.text_input("输入另存名称", Field::DecisionName { row: index }, name);
            }
            Some(decision) => {
                decisions[index] = decision;
                *summary = None;
            }
            None => {}
        }
    }

    pub(super) fn retarget_review(&mut self) {
        let Some(Dialog::Review {
            draft,
            conflict_task: None,
            ..
        }) = self.dialogs.last()
        else {
            return;
        };
        let draft = draft.clone();
        let query = match draft.op {
            Operation::Upload | Operation::Copy | Operation::Move => {
                View::Directory(draft.target.clone())
            }
            Operation::Download => View::Local(draft.target.clone()),
            _ => return,
        };
        if draft.op != Operation::Upload {
            self.close_dialog();
        }
        self.picker(PickPurpose::Retarget(draft), query);
    }

    pub(super) fn back_review(&mut self) {
        let Some(Dialog::Review {
            draft,
            conflict_task: None,
            ..
        }) = self.dialogs.last()
        else {
            return;
        };
        if draft.op != Operation::Upload {
            return;
        }
        let draft = draft.clone();
        self.close_dialog();
        self.picker(PickPurpose::Source, View::Local(self.initial_local()));
        if let Some(Dialog::Picker(picker)) = self.dialogs.last_mut() {
            picker.selected = draft.sources;
            picker.cloud_target = Some(draft.target);
        }
    }

    pub(super) fn special_choice(&mut self, choice: Choice) {
        match choice {
            Choice::NewRule(upload) => self.new_rule(upload),
            Choice::Job(job) => self.job_info(job),
            Choice::JobTasks(job) => {
                self.set_page(Page::Transfers);
                self.transfer_scope = Some(job);
                self.rule_scope = None;
                self.filter = Filter::All;
                self.task_page(0);
            }
            Choice::FailedParent(task)=>self.task_info(*task),
            Choice::RuleTasks(rule,issues) => {
                self.set_page(Page::Transfers);
                self.rule_scope = Some(rule);
                self.transfer_scope = None;
                self.filter = if issues {Filter::Unknown}else{Filter::All};
                self.task_page(0);
            }
            Choice::LocateRule(rule) => {
                self.set_page(Page::Sync);
                if let Some(index) = self.rules.iter().position(|item| item.id == rule) {
                    self.sync.index = index;
                }
            }
            Choice::RuleDelete(rule) => self.confirm_control(
                "删除同步规则",
                format!("删除「{}」后停止调度及当前轮次，保留两端文件和待核查记录。",rule.spec.name),
                Scope::Rule(rule.id),
                Action::Delete,
                rule.revision,
            ),
            Choice::ClearTask{id,name,revision}=>self.dialog(
                "移除任务",
                vec![format!("{name} · 仅移除记录，保留文件。")],
                vec![("取消",Choice::Close),("移除",Choice::Write(Write::Control{scope:Scope::Task(id),action:Action::Clear,revision}))],
                true,
            ),
            Choice::TaskCancel(task) => self.confirm_control(
                "取消任务",
                format!("任务：{}。服务会核查已提交的步骤。", task.name),
                Scope::Task(task.id),
                Action::Cancel,
                task.revision,
            ),
            Choice::Release(task) => self.confirm_control(
                "解除目标占用",
                format!("请先人工核实结果。解除后排队中的写入可能立即执行，旧任务仍记为未确认。\n任务 {}（{}），目标 {}。",task.name,task.id,if task.target.is_empty() { "尚未确认" } else { cloud139::display_path(&task.target) }),
                Scope::Task(task.id), Action::Release, task.revision,
            ),
            Choice::TaskForget(task) => self.confirm_control(
                "结束跟踪",
                "仍保留目标占用。按 f 筛选「已结束跟踪」可重新查询或解除占用。".into(),
                Scope::Task(task.id),
                Action::Forget,
                task.revision,
            ),
            Choice::JobCancel(job) => self.confirm_control(
                "取消批次",
                format!("批次：{job}。服务会核查已提交的步骤。"),
                Scope::Job(job),
                Action::Cancel,
                self.revision,
            ),
            Choice::TaskTarget(task) => {
                let mut buttons = vec![("关闭", Choice::Close)];
                let target = if task.target.is_empty() {
                    "实际落点尚未确认".into()
                } else {
                    buttons.push(("复制路径", Choice::CopyPath(task.target.clone())));
                    cloud139::display_path(&task.target).to_owned()
                };
                self.dialog("任务目标", vec![target], buttons, false);
            }
            Choice::ReviewConflict(task) => self.prepare_conflict(task),
            _ => {}
        }
    }
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && !matches!(value, "." | "..")
        && !value.contains(['/', '\\'])
        && !value.chars().any(char::is_control)
}
