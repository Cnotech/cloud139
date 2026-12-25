use super::{App, Dialog, Field, Request, View};
use crate::protocol::Event;

impl App {
    pub(in crate::tui) fn download_dir(&self) -> &str {
        self.download.as_deref().unwrap_or(&self.default_download)
    }

    // 未改动预填路径时，浏览和验证仍使用服务端给出的完整路径。
    pub(super) fn download_input_path(&self, value: String) -> String {
        let original = self.download_dir();
        if value == cloud139::display_path(original) {
            original.to_owned()
        } else {
            value
        }
    }

    pub(super) fn validate_download(&mut self, path: String) {
        let view = self.next_id();
        let path = self.download_input_path(path);
        self.text_input(
            "下载目录",
            Field::Download(Some(view)),
            cloud139::display_path(&path).to_owned(),
        );
        self.message = "正在验证目录…".into();
        self.outgoing.push(Request::Browse {
            view,
            query: View::Local(path),
            directory_id: None,
            page: 1,
        });
    }

    // 只有当前输入框的验证请求可以保存目录。取消后忽略迟到的响应。
    pub(super) fn download_response(&mut self, event: &Event) -> bool {
        let Some(Dialog::Input {
            field: Field::Download(Some(id)),
            ..
        }) = self.dialogs.last()
        else {
            return false;
        };
        match event {
            Event::Page { view, path, .. } if view == id && !path.is_empty() => {
                self.close_dialog();
                self.save_download(path.clone());
            }
            Event::PageError { view, .. } | Event::Page { view, .. } if view == id => {
                if let Some(Dialog::Input { field, .. }) = self.dialogs.last_mut() {
                    *field = Field::Download(None);
                }
                self.message = match event {
                    Event::PageError { message, .. } => message.clone(),
                    _ => "未能确认下载目录".into(),
                };
            }
            _ => return false,
        }
        true
    }

    pub(super) fn save_download(&mut self, path: String) {
        self.download = Some(path);
        self.notify(super::NoticeKind::Success, "已更新本次会话的下载目录");
    }
}
