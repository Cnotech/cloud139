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
    let origin = "https://api.github.com";
    #[cfg(feature = "offline-tui")]
    let origin = &crate::server::mock_origin().ok()?;

    fetch(origin, Duration::from_secs(5)).await
}

async fn fetch(origin: &str, timeout: Duration) -> Option<Version> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("cloud139/", env!("CARGO_PKG_VERSION")))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let response = client
        .get(format!("{origin}/repos/Cnotech/cloud139/releases/latest"))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let release = response.json::<Release>().await.ok()?;
    let tag = release.tag_name;
    Version::parse(tag.strip_prefix('v').unwrap_or(&tag)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    #[tokio::test]
    async fn release_check_ignores_errors_invalid_tags_and_timeouts() {
        let server = MockServer::start();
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
                fetch(&server.base_url(), Duration::from_millis(200)).await,
                None
            );
            release.assert_calls(1);
            release.delete();
        }
    }
}
