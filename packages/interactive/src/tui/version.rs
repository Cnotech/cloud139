use std::{borrow::Cow, cmp::Ordering, time::Duration};

use semver::Version;
use serde::Deserialize;

use super::app::App;

pub(super) const CURRENT: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const CLIENT_TITLE: &str = concat!("cloud139 v", env!("CARGO_PKG_VERSION"));

impl App {
    pub(super) fn terminal_title(&self) -> Cow<'_, str> {
        let title = self
            .server_version
            .as_ref()
            .and_then(|server| server.mismatch_title.as_deref())
            .unwrap_or(CLIENT_TITLE);
        match self.update.available() {
            Some(version) => format!("{title} · 有新版本 {version}").into(),
            None => title.into(),
        }
    }
}

fn compare_client(version: &Version) -> Ordering {
    let client = Version::parse(env!("CARGO_PKG_VERSION")).expect("软件版本应符合语义化版本规范");
    version.cmp_precedence(&client)
}

pub(super) struct ServerVersion {
    pub display: String,
    order: Ordering,
    mismatch_title: Option<String>,
}

impl ServerVersion {
    pub fn new(version: Version) -> Self {
        let order = compare_client(&version);
        Self {
            display: format!("v{version}"),
            order,
            mismatch_title: (!order.is_eq())
                .then(|| format!("cloud139 ⚠ 客户端 {CURRENT} / 服务端 v{version}")),
        }
    }

    pub fn matches_client(&self) -> bool {
        self.order == Ordering::Equal
    }

    pub fn marker(&self) -> &'static str {
        if self.matches_client() {
            ""
        } else {
            "  ⚠ 版本不一致"
        }
    }

    pub fn toast(&self) -> Option<String> {
        match self.order {
            Ordering::Less => Some(format!(
                "服务端版本较旧（{}），部分功能可能不可用",
                self.display
            )),
            Ordering::Greater => Some(format!("客户端版本较旧（{CURRENT}），建议升级")),
            Ordering::Equal => None,
        }
    }

    pub fn advice(&self) -> Option<(&'static str, &'static str)> {
        match self.order {
            Ordering::Less => Some(("⚠ 服务端版本较旧", "建议在传输任务完成后升级并重启服务端")),
            Ordering::Greater => Some(("⚠ 客户端版本较旧", "建议升级并重启客户端")),
            Ordering::Equal => None,
        }
    }
}

pub(super) enum Update {
    Checking,
    Unavailable,
    Known { display: String, order: Ordering },
}

impl Update {
    pub fn finished(latest: Option<Version>) -> Self {
        match latest {
            Some(version) => Self::Known {
                display: format!("v{version}"),
                order: compare_client(&version),
            },
            None => Self::Unavailable,
        }
    }

    pub fn available(&self) -> Option<&str> {
        match self {
            Self::Known {
                display,
                order: Ordering::Greater,
            } => Some(display),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

// 沿用 GitHub CLI 的优先级，空值不遮挡下一个变量。
fn github_token(read: impl Fn(&str) -> Option<String>) -> Option<String> {
    ["GH_TOKEN", "GITHUB_TOKEN"]
        .into_iter()
        .filter_map(read)
        .find(|value| !value.trim().is_empty())
}

pub(super) async fn latest() -> Option<Version> {
    #[cfg(not(feature = "offline-tui"))]
    let (api, web) = ("https://api.github.com", "https://github.com");
    #[cfg(feature = "offline-tui")]
    let origin = crate::server::mock_origin().ok()?;
    #[cfg(feature = "offline-tui")]
    let (api, web) = (origin.as_str(), origin.as_str());

    // 离线构建只连接回环模拟服务，不读取真实凭据。
    let token = if cfg!(feature = "offline-tui") {
        None
    } else {
        github_token(|key| std::env::var(key).ok())
    };
    tokio::time::timeout(Duration::from_secs(5), fetch(api, web, token.as_deref()))
        .await
        .ok()?
}

async fn fetch(api: &str, web: &str, token: Option<&str>) -> Option<Version> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("cloud139/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    // 给备用查询保留时间。遇到限流或网络故障时只读取发布页的跳转目标。
    if let Some(version) = from_api(&client, api, token, Duration::from_secs(3)).await {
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

async fn from_api(
    client: &reqwest::Client,
    origin: &str,
    token: Option<&str>,
    timeout: Duration,
) -> Option<Version> {
    let mut request = client
        .get(format!("{origin}/repos/Cnotech/cloud139/releases/latest"))
        .timeout(timeout);
    if let Some(token) = token {
        request = request.bearer_auth(token.trim());
    }
    let response = request.send().await.ok()?;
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

    #[test]
    fn github_token_follows_github_cli_precedence_and_skips_blank_values() {
        for (gh, github, expected) in [
            (Some("first"), Some("second"), Some("first")),
            (Some("  "), Some("second"), Some("second")),
            (None, Some("second"), Some("second")),
            (None, Some(""), None),
            (None, None, None),
        ] {
            let token = github_token(|key| match key {
                "GH_TOKEN" => gh.map(str::to_owned),
                "GITHUB_TOKEN" => github.map(str::to_owned),
                _ => panic!("未知环境变量"),
            });
            assert_eq!(token.as_deref(), expected);
        }
    }

    #[tokio::test]
    async fn release_check_uses_only_the_projects_release_redirect_when_rate_limited() {
        let server = MockServer::start();
        let origin = server.base_url();
        let api = server.mock(|when, then| {
            when.method(GET)
                .path("/repos/Cnotech/cloud139/releases/latest")
                .header("Authorization", "Bearer mock-github-token");
            then.status(403);
        });
        for (repo, expected) in [
            ("Cnotech/cloud139", Some(Version::new(7, 1, 2))),
            ("other/project", None),
        ] {
            let mut page = server.mock(|when, then| {
                when.method("HEAD")
                    .path("/Cnotech/cloud139/releases/latest")
                    .header_missing("Authorization");
                then.status(302)
                    .header("Location", format!("{origin}/{repo}/releases/tag/v7.1.2"));
            });
            assert_eq!(
                fetch(&origin, &origin, Some(" mock-github-token ")).await,
                expected
            );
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
                    .path("/repos/Cnotech/cloud139/releases/latest")
                    .header_missing("Authorization");
                then.status(status)
                    .body(body)
                    .delay(Duration::from_millis(delay));
            });
            assert_eq!(
                from_api(
                    &client,
                    &server.base_url(),
                    None,
                    Duration::from_millis(200)
                )
                .await,
                None
            );
            release.assert_calls(1);
            release.delete();
        }
    }
}
