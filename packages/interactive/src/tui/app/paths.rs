use super::{
    App, Dialog, Draft, Field, Item, Listing, PickPurpose, Picker, Row, RuleSpec, View,
    service_path::{insert_source, service_name, service_parent, service_resolve},
};
use crate::protocol::Operation;
use crossterm::event::KeyCode;

impl PickPurpose {
    pub(super) fn save_share(&self) -> bool {
        matches!(self, Self::Draft(d) | Self::Retarget(d) if d.op == Operation::SaveShare)
    }
    fn actions(&self, back: bool) -> Vec<(&'static str, &'static str, KeyCode)> {
        let mut actions = vec![(if back { "上一步" } else { "取消" }, "Esc", KeyCode::Esc)];
        if matches!(self, Self::Source) {
            actions.push(("勾选", "Space", KeyCode::Char(' ')));
            actions.push(("查看已选", "F7", KeyCode::F(7)));
        }
        if self.save_share() {
            actions.push(("新建文件夹", "F7", KeyCode::F(7)));
        }
        actions.push(("输入路径", "F8", KeyCode::F(8)));
        let confirm = match self {
            PickPurpose::Source => "下一步",
            PickPurpose::RuleLocal(r) | PickPurpose::RuleCloud(r) if !r.name.is_empty() => {
                "选用此目录"
            }
            PickPurpose::RuleLocal(r) if r.upload => "下一步",
            PickPurpose::RuleCloud(r) if !r.upload => "下一步",
            PickPurpose::DefaultDownload => "保存",
            PickPurpose::RuleLocal(_) | PickPurpose::RuleCloud(_) => "预览同步",
            PickPurpose::PickerTarget => "选用此目录",
            PickPurpose::Draft(d) | PickPurpose::Retarget(d) => match d.op {
                Operation::SaveShare => "转存到此处",
                Operation::Copy => "复制到此处",
                Operation::Move => "移动到此处",
                Operation::Download => "预览下载",
                _ => "选用此目录",
            },
        };
        actions.push((confirm, "F9", KeyCode::F(9)));
        actions
    }
}

impl App {
    pub(super) fn navigate(&mut self, query: View, anchor: Option<String>) {
        if !self.ready() {
            return;
        }
        let id = self.next_id();
        let mut listing = Listing::new(id, query);
        listing.anchor = anchor;
        self.open_listing(listing);
    }

    pub(super) fn open_listing(&mut self, listing: Listing) {
        self.sorting = None;
        // 延迟刷新仅属于原视图，返回时由其过期标记触发。
        self.files_due = false;
        self.back.push(std::mem::replace(&mut self.files, listing));
        self.browse(self.files.id, 1);
    }

    pub(super) fn up_files(&mut self) {
        self.sorting = None;
        if let Some(old) = self.back.pop() {
            self.files_due = false;
            self.files = old;
            let reordered =
                matches!(self.files.query, View::Directory(_)) && self.files.order != self.order;
            if reordered {
                self.files.off_page = self.files.checked_items();
            }
            if self.files.stale || reordered {
                self.refresh_files();
                return;
            }
            // 旧响应可能已在当前视图切换期间被丢弃。
            let pending = self.files.pending.take();
            if let Some(page) = pending {
                self.browse(self.files.id, page);
            }
        } else if let View::Directory(path) = &self.files.query
            && path != "/"
        {
            let query = View::Directory(cloud_parent(path));
            let id = self.next_id();
            self.files_due = false;
            self.files = Listing::new(id, query);
            self.browse(id, 1);
        }
    }

    pub(super) fn initial_local(&self) -> String {
        if self.local {
            std::env::current_dir()
                .ok()
                .and_then(|path| path.into_os_string().into_string().ok())
                .unwrap_or_default()
        } else {
            String::new()
        }
    }

    pub(super) fn cwd_cloud(&self) -> String {
        match &self.files.query {
            View::Directory(path) => path.clone(),
            View::Search { .. } => self
                .back
                .iter()
                .rev()
                .find_map(|listing| match &listing.query {
                    View::Directory(path) => Some(path.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "/".into()),
            _ => "/".into(),
        }
    }

    fn upload_target(&self) -> Option<String> {
        match (&self.page, &self.files.query) {
            (super::Page::Files, View::Directory(path)) => Some(path.clone()),
            _ => None,
        }
    }

    pub(super) fn picker(&mut self, purpose: PickPurpose, query: View) {
        if !self.ready() {
            return;
        }
        let id = self.next_id();
        self.message.clear();
        let title = match &purpose {
            PickPurpose::Draft(draft) | PickPurpose::Retarget(draft) => match draft.op {
                Operation::Download if self.local => "下载到本地",
                Operation::Download => "下载到服务主机",
                Operation::SaveShare => "转存到我的云盘",
                Operation::Copy => "复制到",
                Operation::Move => "移动到",
                Operation::Upload if matches!(purpose, PickPurpose::Retarget(_)) => "更改上传位置",
                Operation::Upload => "选择上传位置",
                _ => "选择云端目录",
            },
            PickPurpose::DefaultDownload => "下载目录",
            PickPurpose::PickerTarget => "选择上传位置",
            PickPurpose::Source if self.local => "选择上传来源",
            PickPurpose::Source => "选择服务主机上的来源",
            _ if matches!(query, View::Local(_)) => "选择服务主机上的目录",
            _ => "选择云端目录",
        };
        let cloud_target = if matches!(purpose, PickPurpose::Source) {
            self.upload_target()
        } else {
            None
        };
        self.dialogs.push(Dialog::Picker(Box::new(Picker {
            creating: None,
            title,
            listing: Listing::new(id, query),
            filter: Default::default(),
            actions: purpose.actions(!self.dialogs.is_empty()),
            purpose,
            selected: Vec::new(),
            chosen: None,
            cloud_target,
            button: None,
        })));
        self.browse(id, 1);
    }

    pub(super) fn picker_navigate(&mut self, query: View) {
        self.message.clear();
        let id = self.next_id();
        if let Some(Dialog::Picker(picker)) = self.dialogs.last_mut() {
            picker.button = None;
            picker.filter = Default::default();
            picker.listing = Listing::new(id, query);
            self.browse(id, 1);
        }
    }

    pub(super) fn picker_open(&mut self) {
        let Some(Dialog::Picker(picker)) = self.dialogs.last() else {
            return;
        };
        if picker.listing.page == 0 {
            if picker.listing.error.is_some() {
                self.browse(picker.listing.id, 1);
            }
            return;
        }
        let list = picker.visible_list();
        match picker.focused_row() {
            Some(Row::Parent) => self.picker_up(),
            Some(Row::More)
                if !picker.filtering()
                    || !matches!(list.query, View::Local(_))
                    || picker.filter.local.is_some() =>
            {
                self.browse(list.id, list.page + 1)
            }
            Some(Row::Entry(item)) if item.dir => {
                let item = item.clone();
                let id = self.next_id();
                if let Some(Dialog::Picker(picker)) = self.dialogs.last_mut() {
                    picker.filter = Default::default();
                    picker.listing = picker.listing.child(id, &item);
                    self.message.clear();
                    self.browse(id, 1);
                }
            }
            Some(Row::Entry(_)) => self.picker_check(),
            None if list.error.is_some() => self.browse(list.id, list.page + 1),
            _ => {}
        }
    }

    pub(super) fn picker_up(&mut self) {
        let Some(Dialog::Picker(picker)) = self.dialogs.last() else {
            return;
        };
        let path = &picker.listing.path;
        if matches!(picker.listing.query, View::Local(_)) {
            if let Some(parent) = service_parent(path) {
                self.picker_navigate(View::Local(parent.to_string()));
            }
        } else if path != "/" {
            self.picker_navigate(View::Directory(cloud_parent(path)));
        }
    }

    pub(super) fn picker_path(&mut self) {
        if let Some(Dialog::Picker(picker)) = self.dialogs.last()
            && picker.is_source()
        {
            self.text_input("输入路径", Field::UploadPath, String::new());
        } else if matches!(self.dialogs.last(), Some(Dialog::Picker(_))) {
            self.text_input("定位目录", Field::PickerPath, String::new());
        }
    }

    pub(super) fn picker_locate(&mut self, value: &str) {
        let Some(Dialog::Picker(picker)) = self.dialogs.last() else {
            return;
        };
        if matches!(picker.listing.query, View::Local(_)) {
            if let Some(path) = service_resolve(&picker.listing.path, value) {
                self.picker_navigate(View::Local(path));
            } else {
                self.message = "请输入服务主机上的目录路径".into();
            }
        } else {
            let path = cloud_resolve(&picker.listing.path, value);
            self.picker_navigate(View::Directory(path));
        }
    }

    pub(super) fn picker_check(&mut self) {
        let Some(Dialog::Picker(picker)) = self.dialogs.last_mut() else {
            return;
        };
        if !matches!(picker.purpose, PickPurpose::Source) {
            return;
        }
        let Some(Row::Entry(item)) = picker.focused_row() else {
            return;
        };
        let item = item.clone();
        self.message.clear();
        if let Some(index) = picker
            .selected
            .iter()
            .position(|source| source.path == item.path)
        {
            picker.selected.remove(index);
        } else {
            insert_source(&mut picker.selected, item);
        }
    }

    fn picker_target(&mut self) {
        let Some(Dialog::Picker(picker)) = self.dialogs.last() else {
            return;
        };
        if picker.is_source() {
            let target = picker
                .cloud_target
                .clone()
                .unwrap_or_else(|| self.cwd_cloud());
            self.picker(PickPurpose::PickerTarget, View::Directory(target));
        }
    }

    pub(super) fn picker_confirm(&mut self) {
        let Some(Dialog::Picker(picker)) = self.dialogs.last() else {
            return;
        };
        if picker.listing.page == 0 || picker.listing.path.is_empty() {
            self.message = "请先等待目录验证成功".into();
            return;
        }
        if picker.is_source() && picker.selected.is_empty() {
            self.message = "请先勾选上传来源".into();
            return;
        }
        if picker.is_source() && picker.cloud_target.is_none() {
            self.picker_target();
            return;
        }
        let path = picker.listing.path.clone();
        match picker.purpose.clone() {
            PickPurpose::Source => self.prepare(Draft {
                op: Operation::Upload,
                sources: picker.selected.clone(),
                target: picker.cloud_target.clone().unwrap_or_else(|| "/".into()),
            }),
            PickPurpose::Draft(mut draft) | PickPurpose::Retarget(mut draft) => {
                if matches!(picker.purpose, PickPurpose::Retarget(_))
                    && (draft.op == Operation::Upload || draft.share_download())
                {
                    // 用户选定新目标后才放弃旧预览，Esc 返回时保持原来的清单和决策。
                    self.close_dialog();
                    self.close_dialog();
                }
                draft.target = path;
                self.prepare(draft);
            }
            PickPurpose::DefaultDownload => {
                self.close_dialog();
                self.save_download(path);
            }
            PickPurpose::PickerTarget => {
                self.close_dialog();
                if let Some(Dialog::Picker(source)) = self.dialogs.last_mut() {
                    source.cloud_target = Some(path);
                    self.picker_confirm();
                }
            }
            PickPurpose::RuleLocal(mut rule) => {
                rule.local = path;
                if matches!(self.dialogs.iter().rev().nth(1), Some(Dialog::Advanced(_))) {
                    self.close_dialog();
                    self.update_rule(rule);
                } else if rule.upload {
                    self.picker(
                        PickPurpose::RuleCloud(rule),
                        View::Directory(self.cwd_cloud()),
                    );
                } else {
                    self.preview_rule(rule);
                }
            }
            PickPurpose::RuleCloud(mut rule) => {
                rule.cloud = path;
                if matches!(self.dialogs.iter().rev().nth(1), Some(Dialog::Advanced(_))) {
                    self.close_dialog();
                    self.update_rule(rule);
                } else if !rule.upload {
                    self.picker(
                        PickPurpose::RuleLocal(rule),
                        View::Local(self.initial_local()),
                    );
                } else {
                    self.preview_rule(rule);
                }
            }
        }
    }

    pub(super) fn new_rule(&mut self, upload: bool) {
        self.manual_rule_name = false;
        let rule = RuleSpec {
            name: String::new(),
            local: String::new(),
            cloud: "/".into(),
            upload,
            interval_minutes: 15,
            stable_for: crate::protocol::default_stability(),
            excludes: vec![crate::sync::MAC.into(), crate::sync::WINDOWS.into()],
        };
        if upload {
            self.picker(
                PickPurpose::RuleLocal(rule),
                View::Local(self.initial_local()),
            );
        } else {
            self.picker(
                PickPurpose::RuleCloud(rule),
                View::Directory(self.cwd_cloud()),
            );
        }
    }

    pub(super) fn upload_paths(&mut self, locate: bool) {
        let [
            ..,
            Dialog::Picker(picker),
            Dialog::Input {
                value,
                field: Field::UploadPath,
                ..
            },
        ] = self.dialogs.as_mut_slice()
        else {
            return;
        };
        let paths = match parse_paths(value, self.local) {
            Ok(paths) => paths,
            Err(error) => {
                self.message = error.into();
                return;
            }
        };
        if locate && paths.len() != 1 {
            self.message = "定位目录时只能输入一条路径".into();
            return;
        }
        let Some(items) = paths
            .iter()
            .map(|path| upload_source(&picker.listing.path, path))
            .collect::<Option<Vec<_>>>()
        else {
            self.message = "请先选择目录，或输入服务主机上的绝对路径".into();
            return;
        };
        if locate {
            self.close_dialog();
            self.picker_navigate(View::Local(items[0].path.clone()));
        } else {
            for item in items {
                insert_source(&mut picker.selected, item);
            }
            picker.button = None;
            self.close_dialog();
        }
    }

    #[cfg(windows)]
    pub(in crate::tui) fn windows_paths(&mut self, value: &str) {
        if !self.local {
            log::debug!(target: "cloud139::debug", "忽略跨机拖入 event=drop_paths reason=remote");
            self.notify(
                super::NoticeKind::Warning,
                "请按 u 选择服务主机上的文件，跨机拖入不会上传",
            );
            return;
        }
        match parse_paths(value, true) {
            Ok(paths)
                if paths
                    .iter()
                    .all(|path| super::service_path::windows_absolute(path)) =>
            {
                return self.prepare_dropped_paths(paths);
            }
            Ok(paths) => log::debug!(target: "cloud139::debug",
                "拖入路径缺少 Windows 绝对路径前缀 event=drop_paths reason=not_absolute count={}", paths.len()),
            Err(reason) => log::debug!(target: "cloud139::debug",
                "拖入路径解析失败：{reason} event=drop_paths reason=invalid_format"),
        }
        self.notify(
            super::NoticeKind::Warning,
            "无法识别拖入路径，请按 u 选择上传来源",
        );
    }

    pub(super) fn pasted_paths(&mut self, value: &str) {
        if !self.ready() {
            return;
        }
        if !self.local {
            self.notify(
                super::NoticeKind::Warning,
                "请按 u 选择服务主机上的文件，跨机拖入不会上传",
            );
            return;
        }
        match parse_paths(value, true) {
            Ok(paths) => self.prepare_dropped_paths(paths),
            Err(reason) => {
                log::debug!(target: "cloud139::debug",
                    "粘贴路径解析失败：{reason} event=drop_paths reason=invalid_format");
                self.notify(
                    super::NoticeKind::Warning,
                    "路径格式不明确，请按 u 选择来源",
                );
            }
        }
    }

    fn prepare_dropped_paths(&mut self, paths: Vec<String>) {
        let base = self.initial_local();
        let mut sources = Vec::new();
        for path in paths {
            let Some(item) = upload_source(&base, &path) else {
                log::debug!(target: "cloud139::debug",
                    "拖入路径无法定位 event=drop_paths reason=resolve_failed");
                self.notify(
                    super::NoticeKind::Warning,
                    "无法识别拖入路径，请按 u 选择上传来源",
                );
                return;
            };
            insert_source(&mut sources, item);
        }
        // 拖入已经完成来源选择。没有明确目标时只询问云端目录。
        log::debug!(target: "cloud139::debug",
            "已识别拖入或粘贴路径 event=drop_paths outcome=ok count={}", sources.len());
        let draft = Draft {
            op: Operation::Upload,
            sources,
            target: self.upload_target().unwrap_or_default(),
        };
        if draft.target.is_empty() {
            self.picker(PickPurpose::Draft(draft), View::Directory(self.cwd_cloud()));
        } else {
            self.prepare(draft);
        }
    }
}

fn upload_source(base: &str, value: &str) -> Option<Item> {
    let path = service_resolve(base, value)?;
    Some(Item {
        name: service_name(&path).to_string(),
        path,
        ..Item::default()
    })
}

pub(super) fn cloud_parent(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit_once('/')
        .map(|(parent, _)| if parent.is_empty() { "/" } else { parent })
        .unwrap_or("/")
        .into()
}

pub(super) fn cloud_resolve(base: &str, value: &str) -> String {
    let joined = if value.starts_with('/') {
        value.to_string()
    } else {
        format!("{base}/{value}")
    };
    let mut parts = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

pub(super) fn parse_paths(value: &str, allow_uri: bool) -> Result<Vec<String>, &'static str> {
    let mut paths = Vec::new();
    for line in value.lines() {
        let mut rest = line.trim();
        while !rest.is_empty() {
            if matches!(rest.chars().next(), Some('\'' | '"')) {
                let quote = rest.chars().next().unwrap_or('"');
                let tail = &rest[1..];
                let end = tail.find(quote).ok_or("路径引号未闭合")?;
                paths.push(parse_path(&tail[..end], allow_uri)?);
                rest = tail[end + 1..].trim();
                if !rest.is_empty() && !rest.starts_with(['\'', '"']) {
                    return Err("混合路径格式，请每行输入一个路径");
                }
            } else {
                if rest.split_whitespace().skip(1).any(|word| {
                    word.starts_with('/')
                        || word.starts_with("file://")
                        || word.as_bytes().get(1) == Some(&b':')
                }) {
                    return Err("多个未加引号的路径，请每行输入一个路径");
                }
                paths.push(parse_path(&rest.replace("\\ ", " "), allow_uri)?);
                break;
            }
        }
    }
    if paths.is_empty() {
        Err("请至少输入一个路径")
    } else {
        Ok(paths)
    }
}

fn parse_path(value: &str, allow_uri: bool) -> Result<String, &'static str> {
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err("路径为空或含控制字符");
    }
    let Some(uri) = value.strip_prefix("file://") else {
        return if value.contains("://") {
            Err("仅支持本机文件路径")
        } else {
            Ok(value.to_string())
        };
    };
    if !allow_uri {
        return Err("远程客户端请输入服务主机的路径");
    }
    let path = if uri.starts_with('/') {
        uri
    } else {
        uri.strip_prefix("localhost/")
            .map(|_| &uri["localhost".len()..])
            .ok_or("仅支持本机文件 URI")?
    };
    if path.starts_with("//") || path.contains(['?', '#']) {
        return Err("文件 URI 包含远端地址或额外字段");
    }
    let mut bytes = path.as_bytes().iter().copied();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = bytes.next().and_then(|byte| char::from(byte).to_digit(16));
            let low = bytes.next().and_then(|byte| char::from(byte).to_digit(16));
            match (high, low) {
                (Some(high), Some(low)) => decoded.push((high * 16 + low) as u8),
                _ => return Err("文件 URI 转义无效"),
            }
        } else {
            decoded.push(byte);
        }
    }
    let path = String::from_utf8(decoded).map_err(|_| "文件 URI 不是 UTF-8")?;
    if path.chars().any(char::is_control) {
        return Err("文件 URI 含控制字符");
    }
    if cfg!(windows) && path.as_bytes().get(2) == Some(&b':') {
        Ok(path[1..].to_string())
    } else {
        Ok(path)
    }
}
