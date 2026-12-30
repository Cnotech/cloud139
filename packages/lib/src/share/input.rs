use crate::{ClientError, error::invalid};

/// 区分大小写的分享记录标识。
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ShareId(pub(crate) String);
impl ShareId {
    /// 校验独立标识，拒绝 URL 或路径。
    pub fn parse(s: &str) -> Result<Self, ClientError> {
        if s.is_empty()
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(invalid("分享 ID 格式错误"));
        }
        Ok(Self(s.into()))
    }
    /// 仅在向请求者返回结果时使用，禁止写入日志。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
/// 已验证的链接或单链接文案。
#[derive(Clone)]
pub struct ShareLink {
    pub(crate) id: ShareId,
    pub(crate) code: Option<String>,
}
impl ShareLink {
    /// 只接受两个官方地址。显式提取码与文案内提取码互斥。
    pub fn parse(text: &str, code: Option<&str>) -> Result<Self, ClientError> {
        let bad = || invalid("请提供一条有效的移动云盘 HTTPS 分享链接");
        let text = text.trim();
        if text.matches("://").count() != 1 {
            return Err(bad());
        }
        let start = text.find("https://").ok_or_else(bad)?;
        let token = text[start..]
            .split(|c: char| c.is_whitespace() || "。；，、【】（）<>\"“”".contains(c))
            .next()
            .ok_or_else(bad)?;
        let tail = token.strip_prefix("https://").ok_or_else(bad)?;
        let (host, path) = tail.split_once('/').ok_or_else(bad)?;
        let host = host.strip_suffix(":443").unwrap_or(host);
        let id = if host.eq_ignore_ascii_case("caiyun.139.com") {
            path.strip_prefix("w/i/")
        } else if host.eq_ignore_ascii_case("yun.139.com") {
            path.strip_prefix("shareweb/#/w/i/")
        } else {
            None
        }
        .ok_or_else(bad)?;
        let mut found = code;
        for (_, rest) in text
            .match_indices("提取码")
            .map(|(i, s)| (i, &text[i + s.len()..]))
        {
            if let Some(value) = rest.trim_start().strip_prefix([':', '：']) {
                if found.is_some() {
                    return Err(invalid("提取码来源冲突"));
                }
                found = Some(
                    value
                        .trim_start()
                        .split(|c: char| c.is_whitespace() || "，。；、】）".contains(c))
                        .next()
                        .unwrap_or_default(),
                );
            }
        }
        if let Some(v) = found {
            validate_code(v)?
        }
        Ok(Self {
            id: ShareId::parse(id)?,
            code: found.map(str::to_owned),
        })
    }
    /// 是否已提供提取码。
    pub fn has_code(&self) -> bool {
        self.code.is_some()
    }
    /// 缺码时补充手动输入。
    pub fn with_code(&self, code: &str) -> Result<Self, ClientError> {
        if self.has_code() {
            return Err(invalid("提取码来源冲突"));
        }
        validate_code(code)?;
        Ok(Self {
            id: self.id.clone(),
            code: Some(code.into()),
        })
    }
}
/// 提取码必须为四个非空白可见字符。
pub fn validate_code(s: &str) -> Result<(), ClientError> {
    if s.chars().count() != 4 || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(invalid("提取码应为四个字符"));
    }
    Ok(())
}
/// 校验分享内部的绝对目录路径。
pub fn validate_directory(path: &str) -> Result<(), ClientError> {
    if !path.starts_with('/')
        || path.contains('\\')
        || path.chars().any(char::is_control)
        || path.contains("//")
        || path.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err(invalid("请使用分享内的绝对目录路径"));
    }
    Ok(())
}
/// 从第一页开始，每页最多 100 条。
#[derive(Debug, Clone, Copy)]
pub struct SharePage {
    pub(crate) begin: usize,
    pub(crate) end: usize,
}
impl SharePage {
    /// 校验分页并转换为从 1 起算的闭区间。
    pub fn new(page: usize, size: usize) -> Result<Self, ClientError> {
        if page == 0 || !(1..=100).contains(&size) {
            return Err(invalid("页码应大于零，每页 1 到 100 条"));
        }
        let end = page
            .checked_mul(size)
            .filter(|&v| v <= i32::MAX as usize)
            .ok_or_else(|| invalid("分页区间过大"))?;
        Ok(Self {
            begin: end - size + 1,
            end,
        })
    }
}
impl Default for SharePage {
    fn default() -> Self {
        Self { begin: 1, end: 100 }
    }
}

/// 本地核对分享来源。仅指定 ID 的来源在获取实际路径后继续校验。
pub fn validate_sources(entries: &[crate::EntryRef<'_>]) -> Result<(), ClientError> {
    use crate::models::entry::Target;
    use std::collections::HashSet;
    let mut ids = HashSet::new();
    let mut paths = HashSet::new();
    let mut base = None;
    let bad = || invalid("请选择非空且不重复的同级条目");
    if entries.is_empty() {
        return Err(bad());
    }
    for entry in entries {
        let target = Target::non_root(*entry)?;
        if let Target::Id(id) = target {
            if !ids.insert(id) {
                return Err(bad());
            }
            continue;
        }
        let (path, id) = target.into_path()?;
        let parent = crate::utils::remote_path::parent(&path);
        if base.as_deref().is_some_and(|s: &str| s != parent)
            || id.is_some_and(|id| !ids.insert(id))
        {
            return Err(bad());
        }
        base.get_or_insert_with(|| parent.to_owned());
        if !paths.insert(path) {
            return Err(bad());
        }
    }
    Ok(())
}
