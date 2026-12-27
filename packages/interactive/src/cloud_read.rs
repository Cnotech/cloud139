use cloud139::{
    ClientError, Entry, EntryRef, PersonalDrive,
    list::{ListOrder, ListPage, ListPages, ListPagesOptions},
};
use std::time::Duration;

// 消息和诊断分类均来自固定文本，不能将云端原始响应或目录信息写入日志。
pub(super) fn failure(error: &ClientError) -> (&'static str, &'static str) {
    match error.detail() {
        cloud139::ClientErrorDetail::NotLoggedIn | cloud139::ClientErrorDetail::TokenExpired => {
            ("auth", "登录已失效，请重新登录")
        }
        _ if error.http_status() == Some(401) => ("auth", "登录已失效，请重新登录"),
        _ if error.http_status() == Some(403) => ("forbidden", "没有访问权限"),
        _ if error.is_not_found() => ("not_found", "目录不存在或已移动，请刷新上一级"),
        cloud139::ClientErrorDetail::RemoteNotDirectory { .. }
        | cloud139::ClientErrorDetail::InvalidFilePath => {
            ("invalid_path", "目录路径无效，请检查路径")
        }
        _ if error.is_timeout() => ("timeout", "网络请求超时，请重试"),
        cloud139::ClientErrorDetail::ApiTransient(_) => {
            ("service", "云端服务暂时不可用，请稍后重试")
        }
        _ if error.is_transient() => ("network", "网络连接中断，请检查网络后重试"),
        cloud139::ClientErrorDetail::Json(_) => ("decode", "云端返回的数据异常，请刷新"),
        _ => ("other", "加载失败，请刷新后重试"),
    }
}

fn retry_delay(
    error: &ClientError,
    retries: u32,
    context: std::fmt::Arguments<'_>,
) -> Option<Duration> {
    let retry = retries < 2 && error.is_transient();
    let status = error
        .http_status()
        .map_or_else(|| "-".to_owned(), |s| s.to_string());
    let code = error
        .api_code()
        .filter(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or("-");
    log::debug!(target: "cloud139::debug",
        "云端读取失败 {context} kind={} status={status} code={code} retries={retries} retry={retry}",
        failure(error).0);
    log::logger().flush();
    retry.then(|| Duration::from_secs(1 << retries))
}

// 只有路径查找明确返回缺失才能按不存在处理，不能把 HTTP 错误视为允许创建。
pub(super) async fn metadata(
    drive: PersonalDrive<'_>,
    path: &str,
) -> Result<Option<Entry>, ClientError> {
    let mut retries = 0;
    loop {
        match drive.metadata(path).await {
            Ok(entry) => return Ok(Some(entry)),
            Err(ClientError {
                detail: cloud139::ClientErrorDetail::FileNotFound,
                ..
            }) => return Ok(None),
            Err(error) => {
                let Some(delay) =
                    retry_delay(&error, retries, format_args!("event=metadata_read_failed"))
                else {
                    return Err(error);
                };
                tokio::time::sleep(delay).await;
                retries += 1;
            }
        }
    }
}

// 只重试当前只读页。定位成功后保留分页器，失败时 SDK 不会推进游标。
pub(super) async fn read_page<'a>(
    drive: PersonalDrive<'a>,
    target: EntryRef<'_>,
    pages: &mut Option<ListPages<'a>>,
    view: impl std::fmt::Display,
    page: u32,
    order: ListOrder,
) -> Result<Option<ListPage>, ClientError> {
    let mut retries = 0;
    loop {
        let result = async {
            let cursor = match pages {
                Some(cursor) => cursor,
                None => pages.insert(
                    drive
                        .list_pages_with_options(
                            target,
                            ListPagesOptions::default().with_order(order),
                        )
                        .await?,
                ),
            };
            cursor.next_page_with_info().await
        }
        .await;
        let Err(error) = result else { return result };
        let by_id = matches!(target, EntryRef::Id(_));
        let phase = if pages.is_some() { "list" } else { "resolve" };
        let Some(delay) = retry_delay(
            &error,
            retries,
            format_args!(
                "event=directory_read_failed view={view} page={page} by_id={by_id} phase={phase}"
            ),
        ) else {
            return Err(error);
        };
        tokio::time::sleep(delay).await;
        retries += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_failures_without_showing_raw_details() {
        for (error, kind) in [
            (
                ClientError::new(cloud139::ClientErrorDetail::TokenExpired),
                "auth",
            ),
            (
                ClientError::new(cloud139::ClientErrorDetail::FileNotFound),
                "not_found",
            ),
            (
                ClientError::new(cloud139::ClientErrorDetail::Io(
                    std::io::ErrorKind::TimedOut.into(),
                )),
                "timeout",
            ),
            (
                ClientError::new(cloud139::ClientErrorDetail::Io(
                    std::io::ErrorKind::ConnectionReset.into(),
                )),
                "network",
            ),
            (
                ClientError::new(cloud139::ClientErrorDetail::ApiTransient("私密内容".into())),
                "service",
            ),
            (
                ClientError::new(cloud139::ClientErrorDetail::Api("私密内容".into())),
                "other",
            ),
        ] {
            let (actual, message) = failure(&error);
            assert_eq!(actual, kind);
            assert!(!message.contains("私密内容"));
        }
    }
}
