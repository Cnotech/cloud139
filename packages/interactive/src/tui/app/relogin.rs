use super::{
    App, Dialog, NoticeKind, Request,
    input::{edit_text, move_focus},
    network::qr_lines,
};
use crate::protocol::{LoginToken, ReloginStatus};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Default)]
pub(in crate::tui) struct Relogin {
    pub token: Option<String>,
    pub at: usize,
    pub button: Option<usize>,
    pub qr: Option<Vec<String>>,
    pub pending: Option<u64>,
    pub committing: bool,
    pub message: String,
    pub failed: bool,
}

impl Relogin {
    pub fn verifying(&self) -> bool {
        self.token.is_some() && self.pending.is_some()
    }

    fn fail(&mut self, message: String) {
        self.committing = false;
        self.pending = None;
        self.qr = None;
        self.message = message;
        self.failed = true;
        if self.token.is_some() {
            self.button = None;
        }
    }

    pub(super) fn paste(&mut self, text: &str) {
        if self.pending.is_none()
            && let Some(token) = &mut self.token
        {
            let text: String = text.chars().filter(|c| !c.is_control()).collect();
            token.insert_str(self.at, &text);
            self.at += text.len();
            self.button = None;
            self.message.clear();
        }
    }
}

impl App {
    pub(super) fn open_relogin(&mut self) {
        self.dialogs.push(Dialog::Relogin(Relogin::default()));
        self.refresh_qr();
    }

    fn refresh_qr(&mut self) {
        let id = self.next_id();
        if let Some(Dialog::Relogin(login)) = self.dialogs.last_mut() {
            *login = Relogin {
                pending: Some(id),
                button: Some(2),
                message: "正在获取二维码…".into(),
                ..Default::default()
            };
            // 服务端收到新请求时会同时撤销本会话的旧轮询。
            self.outgoing.push(Request::Relogin { id, token: None });
        }
    }

    pub(super) fn relogin_key(&mut self, key: KeyEvent) {
        let Some(Dialog::Relogin(login)) = self.dialogs.last_mut() else {
            return;
        };
        if login.committing || login.verifying() {
            return;
        }
        let manual = login.token.is_some();
        if move_focus(&mut login.button, 3, key) {
            if !manual && login.button.is_none() {
                login.button = Some(
                    if key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT) {
                        2
                    } else {
                        0
                    },
                );
            }
            return;
        }
        let action = match key.code {
            KeyCode::Enter => login.button.unwrap_or(2),
            KeyCode::F(8) => 1,
            KeyCode::F(9) if manual => 2,
            KeyCode::Char('r') if !manual => 2,
            _ => {
                if let Some(value) = &mut login.token {
                    login.button = None;
                    edit_text(value, &mut login.at, key);
                    login.message.clear();
                }
                return;
            }
        };
        if key.kind != KeyEventKind::Press || !key.modifiers.is_empty() {
            return;
        }
        match action {
            0 => self.close_dialog(),
            1 if !manual => {
                if login.pending.is_some() {
                    self.outgoing.push(Request::LoginCancel);
                }
                *login = Relogin {
                    token: Some(String::new()),
                    ..Default::default()
                };
            }
            2 if manual => {
                let token = login.token.as_deref().unwrap().trim();
                if token.is_empty() {
                    login.fail("请输入 Token".into());
                    return;
                }
                let token = Some(LoginToken(token.to_owned()));
                let id = self.next_view;
                self.next_view += 1;
                login.pending = Some(id);
                login.button = None;
                login.message = "正在验证 Token…".into();
                login.failed = false;
                self.outgoing.push(Request::Relogin { id, token });
            }
            _ => self.refresh_qr(),
        }
    }

    pub(super) fn relogin_update(&mut self, id: u64, status: ReloginStatus) {
        let Some(Dialog::Relogin(login)) = self.dialogs.last_mut() else {
            return;
        };
        if login.pending != Some(id) {
            return;
        }
        match status {
            ReloginStatus::Qr(url) => {
                // 低纠错级别让实际登录链接在 80×24 下仍能显示全部数据行。
                match qr_lines(&url, qrcode::EcLevel::L) {
                    Ok(lines) => {
                        login.qr = Some(lines);
                        login.message = "等待扫码…".into();
                    }
                    Err(_) => {
                        self.outgoing.push(Request::LoginCancel);
                        login.fail("无法显示二维码，请刷新重试".into());
                    }
                }
            }
            ReloginStatus::Scanned => login.message = "已扫码，请在手机上确认".into(),
            ReloginStatus::Verified => {
                if !login.committing {
                    login.committing = true;
                    login.message = "正在保存登录信息…".into();
                    self.outgoing.push(Request::SaveLogin(id));
                }
            }
            ReloginStatus::Failed(message) => login.fail(message),
            ReloginStatus::Saved { changed: true } => {
                // 配置监视器切换账号期间保持弹窗，收到新账号快照后再刷新。
                *login = Relogin {
                    committing: true,
                    message: crate::protocol::VERIFYING_ACCOUNT.into(),
                    ..Default::default()
                };
            }
            ReloginStatus::Saved { changed: false } => {
                self.dialogs.pop();
                self.refresh_files();
                self.outgoing.push(Request::Quota);
                self.notify(NoticeKind::Success, "已重新登录");
            }
        }
    }
}
