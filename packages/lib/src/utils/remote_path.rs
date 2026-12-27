//! 云端路径规范化与跨平台名称校验。
use crate::error::ClientError;

pub(crate) fn validate_name(name: &str) -> Result<(), ClientError> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|c| c.is_control() || "/\\:<>\"|?*".contains(c))
        || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
    {
        return Err(crate::error::invalid(format!(
            "非法或不安全的名称: {name:?}"
        )));
    }
    Ok(())
}

/// 逐段校验扫描得到的相对路径，空段和点目录也必须拒绝。
pub(crate) fn validate_relative_path(path: &str) -> Result<(), ClientError> {
    path.split('/').try_for_each(validate_name)
}

/// 拆分扫描条目的相对路径，顶层条目的父目录用空串表示。
pub(crate) fn split_relative(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// 取云端绝对路径的父目录，根目录的父目录仍为根目录。
pub(crate) fn parent(path: &str) -> &str {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((parent, _)) => parent,
    }
}

/// 供跨越异步调用的路径迭代器复用，避免闭包绑定到特定的借用周期。
pub(crate) fn components(path: &str) -> impl Iterator<Item = &str> {
    fn present(part: &&str) -> bool {
        !part.is_empty()
    }
    path.split('/').filter(present)
}

pub(crate) fn normalize(path: &str) -> Result<String, ClientError> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => {
                validate_name(part)?;
                parts.push(part);
            }
        }
    }
    Ok(format!("/{}", parts.join("/")))
}

pub(crate) fn non_root(path: &str) -> Result<String, ClientError> {
    let path = normalize(path)?;
    if path == "/" {
        return Err(ClientError::new(
            crate::ClientErrorDetail::CannotOperateOnRoot,
        ));
    }
    Ok(path)
}

pub(crate) fn cloud_child_path(parent: &str, name: &str) -> String {
    format!(
        "{}/{}",
        parent.trim_end_matches('/'),
        name.trim_matches('/')
    )
}
