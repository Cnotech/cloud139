use crate::{
    cli::OutputFormat,
    presentation::{
        Present,
        console::{Console, stdout_text, visible},
        format::modified_time,
        progress::transfer::Transfers,
    },
};
use chrono::{DateTime, Utc};
use cloud139::share::*;
use serde_json::{Value, json};
mod cancel;
mod create;
mod list;
mod open;
mod show;
fn time(v: Option<DateTime<Utc>>) -> Option<String> {
    v.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}
fn date(v: Option<DateTime<Utc>>) -> String {
    if v.is_none() {
        "未知".into()
    } else {
        modified_time::text(v)
    }
}
fn expiry(permanent: Option<bool>, at: Option<DateTime<Utc>>) -> String {
    if permanent == Some(true) {
        "长期有效".into()
    } else {
        date(at)
    }
}
fn summary(r: &Summary) -> Value {
    json!({"id":r.id.as_str(),"name":r.name,"status":r.status,"created_at":time(r.created_at),"permanent":r.permanent,"expires_at":time(r.expires_at),"downloads":r.downloads,"saves":r.saves,"views":r.views})
}
fn row(r: &Summary) -> String {
    let state = match r.status {
        Status::Active => "有效",
        Status::Expired => "已过期",
        Status::Invalid => "已失效",
        Status::Unknown => "未知",
    };
    let mut s = format!(
        "{}  {}  {}  创建 {}  到期 {}",
        r.id.as_str(),
        visible(&r.name),
        state,
        date(r.created_at),
        expiry(r.permanent, r.expires_at)
    );
    for (label, n) in [("下载", r.downloads), ("转存", r.saves), ("浏览", r.views)] {
        if let Some(n) = n {
            s.push_str(&format!("  {label} {n}"))
        }
    }
    s
}
fn credentials(s: &mut String, url: Option<&str>, code: Option<&str>, no_code: Option<bool>) {
    if let Some(url) = url {
        s.push_str(&format!("\n链接  {}", visible(url)))
    }
    s.push_str(match no_code {
        Some(true) => "\n提取方式  无需提取码",
        Some(false) => "\n提取方式  需要提取码",
        None => "\n提取方式  未知",
    });
    if let Some(code) = code {
        s.push_str(&format!("\n提取码  {}", visible(code)))
    } else if no_code == Some(false) {
        s.push_str("\n提取码  未获取到提取码");
    }
}
fn emit(c: Console, text: String, data: Value) -> anyhow::Result<()> {
    if c.format == OutputFormat::Text {
        stdout_text(|out, _| writeln!(out, "{text}"))?
    }
    c.result(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_code_warning_requires_a_known_requirement() {
        for (no_code, warn) in [(Some(false), true), (Some(true), false), (None, false)] {
            let mut text = String::new();
            credentials(&mut text, Some("demo"), None, no_code);
            assert_eq!(text.contains("未获取到提取码"), warn, "{text}");
        }
    }
}
