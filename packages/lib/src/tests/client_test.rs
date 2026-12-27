use crate::{client::auth::token::parse_login_token, error::ClientError};

#[test]
fn test_generate_rand_str() {
    let s = crate::utils::crypto::generate_rand_str(10);
    assert_eq!(s.len(), 10);
}

#[test]
fn test_generate_rand_str_empty() {
    let s = crate::utils::crypto::generate_rand_str(0);
    assert_eq!(s.len(), 0);
}

#[test]
fn test_generate_rand_str_charset() {
    let s = crate::utils::crypto::generate_rand_str(1000);
    for c in s.chars() {
        assert!(c.is_ascii_alphanumeric());
    }
}

#[test]
fn test_client_error_display() {
    let err = ClientError::new(crate::ClientErrorDetail::NotLoggedIn);
    assert_eq!(err.to_string(), "未登录");

    let err = ClientError::new(crate::ClientErrorDetail::TokenExpired);
    assert_eq!(err.to_string(), "Token 已过期");

    let err = ClientError::new(crate::ClientErrorDetail::Other("test error".to_string()));
    assert_eq!(err.to_string(), "其他错误: test error");
}

#[test]
fn test_login_invalid_format() {
    let token =
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, "invalid_format");
    let result = parse_login_token(&token);
    assert!(result.is_err());
}

#[test]
fn test_client_error_from_reqwest() {
    let err: ClientError = std::io::Error::new(std::io::ErrorKind::NotFound, "test").into();
    assert!(matches!(
        err,
        ClientError {
            detail: crate::ClientErrorDetail::Io(_),
            ..
        }
    ));
}

#[test]
fn test_client_error_from_config() {
    use crate::error::ConfigError;
    let err: ClientError = ConfigError::NotFound.into();
    assert!(matches!(
        err,
        ClientError {
            detail: crate::ClientErrorDetail::Config(ConfigError::NotFound),
            ..
        }
    ));
}

#[test]
fn test_client_error_from_json() {
    let err = ClientError::new(crate::ClientErrorDetail::Json(Box::new(
        serde_json::from_str::<serde_json::Value>("invalid").unwrap_err(),
    )));
    assert!(
        std::error::Error::source(&err)
            .unwrap()
            .is::<serde_json::Error>()
    );
    assert!(matches!(
        err,
        ClientError {
            detail: crate::ClientErrorDetail::Json(_),
            ..
        }
    ));
}

#[test]
fn test_client_error_other_new() {
    let err = ClientError::new(crate::ClientErrorDetail::Other("custom error".to_string()));
    assert_eq!(err.to_string(), "其他错误: custom error");
}

#[test]
fn timeout_errors_survive_context_and_retry() {
    let error = ClientError::from(std::io::Error::from(std::io::ErrorKind::TimedOut))
        .context("失败")
        .retried(1);
    assert_eq!(error.kind(), crate::ClientErrorKind::Timeout);
    assert_eq!(error.retries(), 1);
    assert!(error.is_transient() && error.is_timeout());
}
