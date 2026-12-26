use super::App;

impl App {
    pub(in crate::tui) fn download_dir(&self) -> &str {
        self.download.as_deref().unwrap_or(&self.default_download)
    }

    pub(super) fn save_download(&mut self, path: String) {
        self.download = Some(path);
        self.notify(super::NoticeKind::Success, "已更新本次会话的下载目录");
    }
}
