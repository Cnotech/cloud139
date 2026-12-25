use super::Item;

fn windows_sep(ch: char) -> bool {
    matches!(ch, '\\' | '/')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HostPath {
    Unix,
    Windows,
}

fn root(value: &str) -> Option<(HostPath, usize)> {
    let (start, rest) = value
        .strip_prefix(r"\\?\")
        .map_or((0, value), |rest| (4, rest));
    let bytes = rest.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && windows_sep(char::from(bytes[2]))
    {
        return Some((HostPath::Windows, start + 3));
    }
    let network = if start > 0
        && rest
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\"))
    {
        Some((start + 4, &rest[4..]))
    } else {
        value.strip_prefix(r"\\").map(|rest| (2, rest))
    };
    if let Some((prefix, rest)) = network {
        let server_end = rest.find(windows_sep)?;
        let share = &rest[server_end + 1..];
        let share_end = share.find(windows_sep).unwrap_or(share.len());
        if server_end > 0 && share_end > 0 {
            return Some((HostPath::Windows, prefix + server_end + 1 + share_end));
        }
        return None;
    }
    value.starts_with('/').then_some((HostPath::Unix, 1))
}

#[cfg(windows)]
pub(super) fn windows_absolute(path: &str) -> bool {
    root(path).is_some_and(|(host, _)| host == HostPath::Windows)
}

fn separator(host: HostPath, ch: char) -> bool {
    match host {
        HostPath::Unix => ch == '/',
        HostPath::Windows => windows_sep(ch),
    }
}

/// 服务主机决定路径语法，客户端仅按路径中的根标记处理导航。
pub(in crate::tui) fn service_parent(path: &str) -> Option<&str> {
    let (host, prefix) = root(path)?;
    let tail = path[prefix..].trim_end_matches(|ch| separator(host, ch));
    if tail.is_empty() {
        return None;
    }
    let length = tail.rfind(|ch| separator(host, ch)).unwrap_or(0);
    Some(&path[..prefix + length])
}

pub(super) fn service_resolve(base: &str, value: &str) -> Option<String> {
    let current = root(base).map(|(host, _)| host);
    if let Some((host, _)) = root(value) {
        return current
            .is_none_or(|current| current == host)
            .then(|| value.to_string());
    }
    let host = current?;
    let sep = match host {
        HostPath::Unix => '/',
        HostPath::Windows => {
            if value.as_bytes().get(1) == Some(&b':') || value.starts_with('\\') {
                return None;
            }
            if base.contains('\\') { '\\' } else { '/' }
        }
    };
    let separator_needed = !base.ends_with(|ch| separator(host, ch));
    if separator_needed {
        Some(format!("{base}{sep}{value}"))
    } else {
        Some(format!("{base}{value}"))
    }
}

pub(super) fn service_name(path: &str) -> &str {
    let Some((host, prefix)) = root(path) else {
        return path;
    };
    path[prefix..]
        .trim_end_matches(|ch| separator(host, ch))
        .rsplit(|ch| separator(host, ch))
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

fn equal_or_child(path: &str, parent: &str, children: bool) -> bool {
    let Some((host, _)) = root(parent) else {
        return path == parent;
    };
    let parts = |value: &str| -> Vec<String> {
        value
            .split(|ch| separator(host, ch))
            .filter(|part| !part.is_empty())
            .map(|part| match host {
                HostPath::Unix => part.to_string(),
                HostPath::Windows => part.to_ascii_lowercase(),
            })
            .collect()
    };
    let path = parts(path);
    let parent = parts(parent);
    path == parent || (children && path.starts_with(&parent))
}

pub(super) fn insert_source(sources: &mut Vec<Item>, item: Item) {
    if sources
        .iter()
        .any(|source| equal_or_child(&item.path, &source.path, source.dir))
    {
        return;
    }
    if item.dir {
        sources.retain(|source| !equal_or_child(&source.path, &item.path, true));
    }
    sources.push(item);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_resolved_for_the_service_host() {
        assert_eq!(
            service_parent("/home/cloud139/目录"),
            Some("/home/cloud139")
        );
        assert_eq!(service_parent("/home"), Some("/"));
        assert_eq!(service_parent("/"), None);
        assert_eq!(service_parent(r"D:\目录\子目录"), Some(r"D:\目录"));
        assert_eq!(service_parent(r"\\?\D:\目录"), Some(r"\\?\D:\"));
        assert_eq!(service_parent(r"\\?\D:\"), None);
        assert_eq!(service_parent(r"\\host\share\目录"), Some(r"\\host\share"));
        assert_eq!(
            service_resolve("/home/cloud139", "空 格").as_deref(),
            Some("/home/cloud139/空 格")
        );
        assert_eq!(
            service_resolve(r"\\?\D:\目录", "空 格").as_deref(),
            Some(r"\\?\D:\目录\空 格")
        );
        assert_eq!(
            service_resolve(r"C:\目录", r"D:\另一目录").as_deref(),
            Some(r"D:\另一目录")
        );
        assert_eq!(service_resolve(r"C:\目录", "D:相对路径"), None);
    }
}
