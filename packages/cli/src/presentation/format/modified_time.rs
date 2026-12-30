//! 文本统一显示北京时间，结构化输出保留 UTC。

use chrono::{DateTime, FixedOffset, Utc};
use serde::Serializer;

pub(super) const HEADER: &str = "修改时间 (UTC+8)";
const FORMAT: &str = "%Y-%m-%d %H:%M:%S";

pub(in crate::presentation) fn text(value: Option<DateTime<Utc>>) -> String {
    let offset = FixedOffset::east_opt(8 * 3600).expect("UTC+8 是有效偏移量");
    value
        .map(|time| time.with_timezone(&offset).format(FORMAT).to_string())
        .unwrap_or_default()
}

pub(in crate::presentation) fn serialize_utc<S: Serializer>(
    value: &Option<DateTime<Utc>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(time) => serializer.collect_str(&time.format(FORMAT)),
        None => serializer.serialize_str(""),
    }
}
