//! 分享的只读遍历和写后核对。
use crate::{ClientError, client::api::share::Api, share::*};
use ShareError as E;
use std::collections::{HashMap, HashSet};
pub(crate) mod create;
pub(crate) mod open;

fn bad() -> ClientError {
    E::ProtocolError.error()
}
async fn page(
    api: &Api<'_>,
    begin: usize,
    end: usize,
) -> Result<crate::client::api::share::Page, ClientError> {
    let p = api.list(begin, end).await?;
    let mut seen = HashSet::new();
    if p.records.len() != p.total.min(end).saturating_sub(begin - 1)
        || p.records.iter().any(|r| !seen.insert(&r.summary.id))
    {
        return Err(bad());
    }
    Ok(p)
}
pub(crate) async fn list(api: &Api<'_>, range: SharePage) -> Result<ShareList, ClientError> {
    let mut p = page(api, range.begin, range.end).await?;
    if range.begin > 1 && p.total == 0 {
        p.total = page(api, 1, 1).await?.total;
        if p.total >= range.begin {
            return Err(bad());
        }
    }
    Ok(ShareList {
        total: p.total,
        items: p.records.into_iter().map(|r| r.summary).collect(),
    })
}
async fn scan(
    api: &Api<'_>,
    ids: &[ShareId],
) -> Result<HashMap<ShareId, ShareDetail>, ClientError> {
    let wanted = ids.iter().collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    let mut found = HashMap::new();
    let mut total = None;
    loop {
        let offset = seen.len();
        let p = page(api, offset + 1, offset + 100).await?;
        if total.replace(p.total).is_some_and(|n| n != p.total) {
            return Err(bad());
        }
        for row in p.records {
            let id = row.summary.id.clone();
            if !seen.insert(id.clone()) {
                return Err(bad());
            }
            if wanted.contains(&id) {
                found.insert(id, row);
            }
        }
        if found.len() == ids.len() || seen.len() == p.total {
            return Ok(found);
        }
    }
}
async fn find(
    api: &Api<'_>,
    ids: &[ShareId],
) -> Result<HashMap<ShareId, ShareDetail>, ClientError> {
    match scan(api, ids).await {
        Err(e) if E::from_error(&e) == Some(E::ProtocolError) => scan(api, ids).await,
        other => other,
    }
}
pub(crate) async fn detail(api: &Api<'_>, id: &ShareId) -> Result<ShareDetail, ClientError> {
    find(api, std::slice::from_ref(id))
        .await?
        .remove(id)
        .ok_or_else(|| E::NotFound.error())
}
async fn delay(attempt: u64) {
    if attempt > 0 {
        tokio::time::sleep(std::time::Duration::from_secs(attempt)).await
    }
}
pub(crate) async fn cancel(api: &Api<'_>, ids: &[ShareId]) -> Result<CancelReport, ClientError> {
    if ids.is_empty() || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err(E::SelectionInvalid.error());
    }
    if find(api, ids).await?.len() != ids.len() {
        return Err(E::NotFound.error());
    }
    // 批次拒绝或回执丢失都不能推断每一项的状态。
    let receipts = api
        .cancel(ids)
        .await
        .unwrap_or_else(|_| vec![None; ids.len()]);
    let mut items = ids
        .iter()
        .map(|id| CancelItem {
            id: id.clone(),
            status: CancelStatus::Unconfirmed,
            error_code: Some(E::Unconfirmed.code()),
        })
        .collect::<Vec<_>>();
    for attempt in 0..3 {
        delay(attempt).await;
        let Ok(remaining) = find(api, ids).await else {
            continue;
        };
        for (item, receipt) in items.iter_mut().zip(&receipts) {
            if item.status != CancelStatus::Unconfirmed {
                continue;
            }
            if remaining.contains_key(&item.id) {
                if *receipt == Some(false) {
                    item.status = CancelStatus::Failed;
                    item.error_code = Some(E::RemoteError.code());
                }
            } else if *receipt == Some(true)
                || api
                    .general(&item.id)
                    .await
                    .is_err_and(|e| E::from_error(&e) == Some(E::Cancelled))
            {
                item.status = CancelStatus::Cancelled;
                item.error_code = None;
            }
        }
        if items.iter().all(|i| i.status != CancelStatus::Unconfirmed) {
            break;
        }
    }
    Ok(CancelReport { items })
}
