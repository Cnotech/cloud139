use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use tokio::task::JoinSet;

use super::app::{App, Content, Dialog};

pub(super) const CURRENT: &str = concat!("v", env!("CARGO_PKG_VERSION"));

pub(super) enum Update {
    Checking(JoinSet<Option<Version>>),
    Finished(Option<Version>),
}

// 任务归弹窗所有。事件循环可以反复等待同一请求，关闭弹窗会自动取消它。
pub(super) async fn check(app: &mut App) {
    let Some(Dialog::Text {
        content: Content::Version(update),
        ..
    }) = app.dialogs.last_mut()
    else {
        return std::future::pending().await;
    };
    let Update::Checking(tasks) = update else {
        return std::future::pending().await;
    };
    if tasks.is_empty() {
        tasks.spawn(latest());
    }
    let latest = tasks.join_next().await.and_then(Result::ok).flatten();
    *update = Update::Finished(latest);
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

async fn latest() -> Option<Version> {
    #[cfg(not(feature = "offline-tui"))]
    let (api, web) = ("https://api.github.com", "https://github.com");
    #[cfg(feature = "offline-tui")]
    let origin = crate::server::mock_origin().ok()?;
    #[cfg(feature = "offline-tui")]
    let (api, web) = (origin.as_str(), origin.as_str());

    tokio::time::timeout(Duration::from_secs(5), fetch(api, web))
        .await
        .ok()?
}

async fn fetch(api: &str, web: &str) -> Option<Version> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("cloud139/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    // 给备用查询保留时间。遇到限流或网络故障时只读取发布页的跳转目标。
    if let Some(version) = from_api(&client, api, Duration::from_secs(3)).await {
        return Some(version);
    }
    let releases = format!("{web}/Cnotech/cloud139/releases");
    let response = client
        .head(format!("{releases}/latest"))
        .send()
        .await
        .ok()?;
    if !response.status().is_redirection() {
        return None;
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()?;
    parse_tag(location.strip_prefix(&format!("{releases}/tag/"))?)
}

async fn from_api(client: &reqwest::Client, origin: &str, timeout: Duration) -> Option<Version> {
    let response = client
        .get(format!("{origin}/repos/Cnotech/cloud139/releases/latest"))
        .timeout(timeout)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let release = response.json::<Release>().await.ok()?;
    parse_tag(&release.tag_name)
}

fn parse_tag(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    #[tokio::test]
    async fn release_check_uses_only_the_projects_release_redirect_when_rate_limited() {
        let server = MockServer::start();
        let origin = server.base_url();
        let api = server.mock(|when, then| {
            when.method(GET)
                .path("/repos/Cnotech/cloud139/releases/latest");
            then.status(403);
        });
        for (repo, expected) in [
            ("Cnotech/cloud139", Some(Version::new(7, 1, 2))),
            ("other/project", None),
        ] {
            let mut page = server.mock(|when, then| {
                when.method("HEAD")
                    .path("/Cnotech/cloud139/releases/latest");
                then.status(302)
                    .header("Location", format!("{origin}/{repo}/releases/tag/v7.1.2"));
            });
            assert_eq!(fetch(&origin, &origin).await, expected);
            page.assert_calls(1);
            page.delete();
        }
        api.assert_calls(2);
    }

    #[tokio::test]
    async fn release_check_ignores_errors_invalid_tags_and_timeouts() {
        let server = MockServer::start();
        let client = reqwest::Client::new();
        let valid = r#"{"tag_name":"v7.1.2"}"#;
        for (status, body, delay) in [
            (403, valid, 0),
            (200, "not json", 0),
            (200, r#"{"tag_name":"unknown"}"#, 0),
            (200, valid, 500),
        ] {
            let mut release = server.mock(|when, then| {
                when.method(GET)
                    .path("/repos/Cnotech/cloud139/releases/latest");
                then.status(status)
                    .body(body)
                    .delay(Duration::from_millis(delay));
            });
            assert_eq!(
                from_api(&client, &server.base_url(), Duration::from_millis(200)).await,
                None
            );
            release.assert_calls(1);
            release.delete();
        }
    }
}
