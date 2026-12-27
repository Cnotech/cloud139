use super::*;
use std::fs;

mod refresh;
mod selection;

fn expiring_config(account: &str) -> Config {
    Config {
        account: account.into(),
        authorization: "old-authorization".into(),
        refresh_token: Some("old-refresh-token".into()),
        token_expire_time: Some(chrono::Utc::now().timestamp_millis() + 60_000),
        ..Config::default()
    }
}
