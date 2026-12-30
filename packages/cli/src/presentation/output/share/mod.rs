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
fn credentials(s: &mut String, url: Option<&str>, code: Option<&str>, auto: Option<bool>) {
    if let Some(url) = url {
        s.push_str(&format!("\n链接  {}", visible(url)))
    }
    if let Some(code) = code {
        s.push_str(&format!("\n提取码  {}", visible(code)))
    }
    s.push_str(match auto {
        Some(true) => "\n自动填充  开启",
        Some(false) => "\n自动填充  关闭",
        None => "\n自动填充  未知",
    });
}
fn emit(c: Console, text: String, data: Value) -> anyhow::Result<()> {
    if c.format == OutputFormat::Text {
        stdout_text(|out, _| writeln!(out, "{text}"))?
    }
    c.result(data)
}
