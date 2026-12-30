use super::{App, Choice, Content, Quit, Status};

pub(in crate::tui) struct ExitPrompt {
    pub heading: String,
    pub peer: Option<String>,
    pub transfers: String,
    pub background: usize,
    pub rules: Vec<String>,
    pub impact: Option<&'static str>,
    pub disconnect: bool,
}

impl ExitPrompt {
    pub(in crate::tui) fn has_activity(&self) -> bool {
        !self.transfers.is_empty() || self.background > 0 || !self.rules.is_empty()
    }
}

impl App {
    fn exit_prompt(&self, shutdown: bool) -> ExitPrompt {
        // 筛选和分页不改变退出范围，当前页仅补充尚未计入全局统计的任务。
        let count = |status, total: usize| {
            total.max(self.tasks.iter().filter(|t| t.status == status).count())
        };
        let running = count(Status::Running, self.totals.running);
        let waiting = count(Status::Waiting, self.totals.waiting);
        let paused = count(Status::Paused, self.totals.paused);
        let total = running + waiting + paused;
        let mut transfers = [("进行中", running), ("排队", waiting), ("已暂停", paused)]
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(label, n)| format!("{label} {n} 项"))
            .collect::<Vec<_>>()
            .join(" · ");
        if self.account.records_unavailable() {
            transfers = "无法读取任务状态".into();
        }
        let rules: Vec<_> = self
            .rules
            .iter()
            .filter(|r| !r.paused)
            .map(|r| r.spec.name.clone())
            .collect();
        let background = self
            .totals
            .background
            .iter()
            .filter(|b| b.pending > 0)
            .count();
        let sync = !rules.is_empty();
        let heading = if !shutdown {
            "仅退出客户端时，后台任务会继续运行。".into()
        } else if !self.local {
            "当前服务端的所有会话都会断开。".into()
        } else if self.account.records_unavailable() {
            "无法确认是否还有后台任务。".into()
        } else {
            match (total > 0, background > 0, sync) {
                (false, false, true) => String::new(),
                (true, false, false) if total == paused => {
                    format!("有 {paused} 项已暂停的传输任务")
                }
                (true, false, false) => format!("还有 {total} 项传输任务未完成"),
                (false, true, false) => format!("还有 {background} 个后台操作未完成"),
                _ => "还有后台任务未完成".into(),
            }
        };
        let impact = match (running + waiting > 0, background > 0, sync) {
            _ if !shutdown => None,
            _ if self.account.records_unavailable() => Some("退出可能中断传输和自动同步。"),
            (true, true, true) => Some("退出后，传输和自动同步将暂停，后台操作可能中断。"),
            (true, true, false) => Some("退出后，传输将暂停，后台操作可能中断。"),
            (false, true, true) => Some("退出后，自动同步将暂停，后台操作可能中断。"),
            (false, true, false) => Some("退出时，未完成的后台操作可能中断。"),
            (true, false, true) => Some("退出后，传输和自动同步将暂停。"),
            (true, false, false) => Some("退出后，未完成的传输将暂停。"),
            (false, false, true) => Some("退出后，自动同步将暂停，直到下次启动。"),
            _ if paused > 0 => Some("退出后，已暂停的任务记录将保留。"),
            _ => None,
        };
        ExitPrompt {
            heading,
            peer: (!self.local).then(|| self.peer.clone()),
            transfers,
            background,
            rules,
            impact,
            disconnect: shutdown,
        }
    }

    pub(super) fn request_exit(&mut self) {
        if !self.connected && !self.peer.is_empty() {
            self.quit = Some(Quit::Client);
        } else if self.local {
            self.confirm_shutdown();
        } else {
            self.dialog(
                "选择退出范围",
                Content::Exit(self.exit_prompt(false)),
                vec![
                    ("取消", Choice::Close),
                    ("仅退出客户端", Choice::ExitClient),
                    ("同时退出服务端", Choice::AskShutdown),
                ],
                false,
            );
            if let Some(super::Dialog::Text { button, .. }) = self.dialogs.last_mut() {
                *button = 1;
            }
        }
    }

    pub(super) fn confirm_shutdown(&mut self) {
        let prompt = self.exit_prompt(true);
        if self.local && !prompt.has_activity() {
            self.quit = Some(Quit::Server);
            return;
        }
        self.dialog(
            if self.local {
                "退出 cloud139"
            } else {
                "确认退出服务端"
            },
            Content::Exit(prompt),
            vec![("取消", Choice::Close), ("确认退出", Choice::Shutdown)],
            true,
        );
    }
}
