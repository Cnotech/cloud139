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
        return Err(ClientError::CannotOperateOnRoot);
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
