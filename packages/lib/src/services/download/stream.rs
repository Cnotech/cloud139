//! 下载直链和按需读取的文件流。
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::transfer::DownloadLink;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::models::entry::Target;
use crate::models::stream::{OpenFileOptions, OpenedFile};
use crate::services::entry;

async fn resolve_file_link<'a>(
    personal: &'a PersonalClient<'_>,
    target: Target,
) -> Result<(DownloadLink<'a>, Option<u64>), ClientError> {
    let (id, size) = match target {
        Target::Id(id) | Target::Located { id, .. } => (id, None),
        Target::Path(path) => {
            let entry = entry::resolve_path(personal, &path).await?;
            if entry.is_folder() {
                return Err(invalid("目标路径不是文件"));
            }
            (entry.id, entry.size)
        }
    };
    Ok((personal.download_link(&id).await?, size))
}

pub(crate) async fn download_url(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    remote: Target,
) -> Result<String, ClientError> {
    let personal = PersonalClient::connect(config, http, ListingRetry::None).await?;
    let (link, _) = resolve_file_link(&personal, remote).await?;
    Ok(link.into_url())
}

pub(crate) async fn open_file(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    remote: Target,
    options: OpenFileOptions,
) -> Result<OpenedFile, ClientError> {
    let personal = PersonalClient::connect(config, http, ListingRetry::None).await?;
    let (link, size) = resolve_file_link(&personal, remote).await?;
    link.open(options.range, size).await
}
