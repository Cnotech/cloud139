use super::{ClientError, E, ShareId, V};
use crate::{
    EntryKind,
    models::list::parse_personal_time,
    share::{ShareDetail, ShareLink, SharedEntry, Status, Summary, recipient_code},
};
use chrono::{DateTime, Utc};

/// 实测只有整批回执。遇到逐项结果时只信任 ID 明确且唯一的状态。
pub(super) fn cancellation(data: &V, ids: &[ShareId]) -> Vec<Option<bool>> {
    fn collect<'a>(
        v: &'a V,
        rows: &mut std::collections::HashMap<&'a str, Option<bool>>,
        failed: &mut bool,
    ) {
        match v {
            V::Object(map) => {
                let status = v["success"].as_bool();
                *failed |= status == Some(false);
                if let Some(id) = v["linkID"].as_str() {
                    rows.entry(id).and_modify(|s| *s = None).or_insert(status);
                }
                for child in map.values() {
                    collect(child, rows, failed)
                }
            }
            V::Array(a) => {
                for v in a {
                    collect(v, rows, failed)
                }
            }
            _ => {}
        }
    }
    let mut rows = std::collections::HashMap::new();
    let mut failed = false;
    collect(data, &mut rows, &mut failed);
    if rows.is_empty() && !failed {
        return vec![Some(true); ids.len()];
    }
    ids.iter()
        .map(|id| rows.get(id.as_str()).copied().flatten())
        .collect()
}
fn bad() -> ClientError {
    E::ProtocolError.error()
}
fn text(v: &V) -> Result<&str, ClientError> {
    v.as_str().filter(|s| !s.is_empty()).ok_or_else(bad)
}
fn rows(v: &V) -> Result<&[V], ClientError> {
    if v.is_null() {
        Ok(&[])
    } else {
        v.as_array().map(Vec::as_slice).ok_or_else(bad)
    }
}
fn count(v: &V) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
fn len(v: &V) -> Result<usize, ClientError> {
    count(v).and_then(|n| n.try_into().ok()).ok_or_else(bad)
}
fn date(v: &V) -> Option<DateTime<Utc>> {
    parse_personal_time(v.as_str()?)
}
fn expiry(v: &V) -> (Option<bool>, Option<DateTime<Utc>>) {
    let time = date(v);
    (
        if v == "" {
            Some(true)
        } else {
            time.map(|_| false)
        },
        time,
    )
}
fn no_code(v: &V) -> Option<bool> {
    v["passwdAutoFill"]
        .as_bool()
        .or_else(|| match count(&v["passwdAutoFill"]) {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        })
}
fn code(v: &V) -> Option<String> {
    v["passwd"]
        .as_str()
        .filter(|s| crate::share::validate_code(s).is_ok())
        .map(str::to_owned)
}
fn link(v: &V, id: &ShareId) -> Option<String> {
    let url = v.as_str()?;
    if url.chars().any(char::is_whitespace)
        || !url.starts_with("https://")
        || !url.ends_with(id.as_str())
    {
        return None;
    }
    (ShareLink::parse(url, None).ok()?.id == *id).then(|| url.into())
}
pub(crate) struct Page {
    pub total: usize,
    pub records: Vec<ShareDetail>,
}
pub(super) fn page(data: &V) -> Result<Page, ClientError> {
    let total = len(&data["count"])?;
    let mut records = vec![];
    for r in rows(&data["outLinks"])? {
        let id = ShareId::parse(text(&r["linkID"])?).map_err(|_| bad())?;
        let (permanent, expires_at) = expiry(&r["expireTime"]);
        let flag = count(&r["isOutLinkInvalid"]);
        let status = if flag == Some(1) {
            Status::Invalid
        } else if expires_at.is_some_and(|t| t <= Utc::now()) {
            Status::Expired
        } else if flag == Some(0) && permanent.is_some() {
            Status::Active
        } else {
            Status::Unknown
        };
        let usable = !matches!(status, Status::Invalid | Status::Expired);
        let no_code = no_code(r);
        records.push(ShareDetail {
            url: link(&r["url"], &id).filter(|_| usable),
            code: recipient_code(code(r), no_code).filter(|_| usable),
            no_code,
            summary: Summary {
                id,
                name: text(&r["lkName"])?.into(),
                status,
                permanent,
                expires_at,
                created_at: date(&r["ctTime"]),
                downloads: count(&r["dlTimes"]),
                saves: count(&r["svTimes"]),
                views: count(&r["brwTimes"]),
            },
        });
    }
    Ok(Page { total, records })
}
pub(crate) struct Receipt {
    pub id: ShareId,
    pub url: String,
    pub code: Option<String>,
    pub no_code: Option<bool>,
}
pub(super) fn receipt(d: &V) -> Option<Receipt> {
    let [r] = d["getOutLinkResSet"].as_array()?.as_slice() else {
        return None;
    };
    let id = ShareId::parse(r["linkID"].as_str()?).ok()?;
    Some(Receipt {
        url: link(&r["linkUrl"], &id)?,
        id,
        code: code(r),
        no_code: no_code(r),
    })
}
pub(crate) struct Window {
    pub title: String,
    pub permanent: Option<bool>,
    pub expires_at: Option<DateTime<Utc>>,
    pub items: Vec<SharedEntry>,
    pub cursor: Option<String>,
}
pub(super) fn window(d: &V, path: &str, link: &ShareId) -> Result<Window, ClientError> {
    let mut items = vec![];
    for (kind, entries, length, id, name) in [
        (EntryKind::Folder, "caLst", "caLength", "caID", "caName"),
        (EntryKind::File, "coLst", "coLength", "coID", "coName"),
    ] {
        let array = rows(&d[entries])?;
        if len(&d[length])? != array.len() {
            return Err(bad());
        }
        for row in array {
            let name = text(&row[name])?;
            if name.contains(['/', '\\'])
                || matches!(name, "." | "..")
                || name.chars().any(char::is_control)
            {
                return Err(bad());
            }
            let sha256 = row["contentHash"]
                .as_str()
                .filter(|hash| {
                    hash.len() == 64
                        && hash.bytes().all(|c| c.is_ascii_hexdigit())
                        && row["contentHashAlgorithm"].as_str().is_some_and(|alg| {
                            alg.eq_ignore_ascii_case("sha256")
                                || alg.eq_ignore_ascii_case("sha-256")
                        })
                })
                .map(str::to_ascii_lowercase);
            items.push(SharedEntry {
                link: link.clone(),
                resource: row["path"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| ShareId(s.into())),
                sha256,
                id: ShareId(text(&row[id])?.into()),
                name: name.into(),
                path: format!("{}/{name}", path.trim_end_matches('/')),
                kind,
                size: count(&row["coSize"]),
                modified_at: date(&row["udTime"]),
            });
        }
    }
    let cursor = match &d["nextPageCursor"] {
        V::Null => None,
        V::String(s) if s.is_empty() => None,
        v => Some(v.to_string()),
    };
    if items.len() > 200 || items.len() < 200 && cursor.is_some() {
        return Err(bad());
    }
    let (permanent, expires_at) = expiry(&d["expireTime"]);
    Ok(Window {
        items,
        cursor,
        title: text(&d["lkName"])?.into(),
        permanent,
        expires_at,
    })
}
