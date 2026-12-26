use super::{
    App, Dialog, NoticeKind, Request,
    input::{edit_text, move_focus},
};
use crate::protocol::{LoginToken, ReloginStatus};
use crate::ui::login::{Codes, ScanState};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Default)]
pub(in crate::tui) struct LoginDialog {
    pub token: Option<String>,
    pub at: usize,
    pub button: Option<usize>,
    pub initial: bool,
    pub scan: ScanState,
    pub pending: Option<u64>,
    pub committing: bool,
    pub message: String,
    pub failed: bool,
}

impl LoginDialog {
    pub fn verifying(&self) -> bool {
        self.token.is_some() && self.pending.is_some()
    }

    fn fail(&mut self, message: String) {
        self.committing = false;
        self.pending = None;
        if self.token.is_some() {
            self.message = message;
            self.button = None;
        } else {
            self.scan = ScanState::Failed(message);
        }
        self.failed = true;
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
    pub(super) fn open_login(&mut self) {
        self.dialogs.push(Dialog::Login(LoginDialog::default()));
        self.refresh_qr();
    }

    pub(super) fn open_token_login(&mut self) {
        self.dialogs.push(Dialog::Login(LoginDialog {
            initial: true,
            token: Some(String::new()),
            ..Default::default()
        }));
    }

    fn refresh_qr(&mut self) {
        let id = self.next_id();
        let initial = !self.ready();
        if let Some(Dialog::Login(login)) = self.dialogs.last_mut() {
            *login = LoginDialog {
                initial,
                pending: Some(id),
                button: Some(2),
                ..Default::default()
            };
            // 服务端收到新请求时会同时撤销本会话的旧轮询。
            self.outgoing.push(Request::Login { id, token: None });
        }
    }

    pub(super) fn login_key(&mut self, key: KeyEvent) {
        let Some(Dialog::Login(login)) = self.dialogs.last_mut() else {
            return;
        };
        if login.committing || login.verifying() {
            return;
        }
        let manual = login.token.is_some();
        if login.initial && !manual && key.kind == KeyEventKind::Press {
            match key.code {
                KeyCode::Char('q') => return self.request_exit(),
                KeyCode::Char('?') => return self.help(),
                _ => {}
            }
        }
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
                *login = LoginDialog {
                    initial: login.initial,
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
                self.outgoing.push(Request::Login { id, token });
            }
            _ => self.refresh_qr(),
        }
    }

    pub(super) fn login_update(&mut self, id: u64, status: ReloginStatus) {
        let Some(login) = self.dialogs.iter_mut().find_map(|d| match d {
            Dialog::Login(login) => Some(login),
            _ => None,
        }) else {
            return;
        };
        if login.pending != Some(id) {
            return;
        }
        match status {
            ReloginStatus::Qr(url) => match Codes::new(&url) {
                Some(codes) => login.scan = ScanState::Waiting(codes),
                None => {
                    self.outgoing.push(Request::LoginCancel);
                    login.fail("无法显示二维码，请刷新重试".into());
                }
            },
            ReloginStatus::Scanned => login.scan = ScanState::Scanned,
            ReloginStatus::Verifying => login.scan = ScanState::Verifying,
            ReloginStatus::Verified => {
                if !login.committing {
                    login.scan = ScanState::Verifying;
                    login.committing = true;
                    login.message = "正在保存登录信息…".into();
                    self.outgoing.push(Request::SaveLogin(id));
                }
            }
            ReloginStatus::Failed(message) => login.fail(message),
            ReloginStatus::Saved { changed: false } if !login.initial => {
                self.dialogs.pop();
                self.refresh_files();
                self.outgoing.push(Request::Quota);
                self.notify(NoticeKind::Success, "已重新登录");
            }
            ReloginStatus::Saved { .. } => {
                // 配置监视器切换账号期间保持弹窗，收到新账号快照后再刷新。
                *login = LoginDialog {
                    initial: login.initial,
                    committing: true,
                    message: crate::protocol::VERIFYING_ACCOUNT.into(),
                    ..Default::default()
                };
            }
        }
    }
}
