use crate::protocol::{
    Item,
    share::{Action, Detail, Node, Record, Reply, Source},
};
use cloud139::{ClientError, Cloud139, EntryKind, EntryRef, share::*};

fn refs(items: &[Item]) -> Vec<EntryRef<'_>> {
    items
        .iter()
        .map(|i| EntryRef::Located {
            path: &i.path,
            id: &i.id,
        })
        .collect()
}
fn record(s: Summary) -> Record {
    Record {
        id: s.id.as_str().into(),
        name: s.name,
        status: s.status,
        created_at: s.created_at.map(|t| t.timestamp()),
        expires_at: s.expires_at.map(|t| t.timestamp()),
        permanent: s.permanent,
    }
}

pub(super) async fn handle(cloud: Cloud139, action: Action) -> Reply {
    match run(cloud, action).await {
        Ok(r) => r,
        Err(e) => {
            let code = ShareError::from_error(&e).map_or("failed", ShareError::code);
            let message = if e.kind() == cloud139::ClientErrorKind::Authentication {
                "登录已失效，请重新登录".into()
            } else {
                e.to_string()
            };
            Reply::Error {
                code: code.into(),
                message,
            }
        }
    }
}
async fn run(cloud: Cloud139, action: Action) -> Result<Reply, ClientError> {
    let d = cloud.personal();
    Ok(match action {
        Action::Check(mut items) => {
            for item in &mut items {
                if item.id.starts_with("search:") {
                    let entry = d.metadata(item.path.as_str()).await?;
                    if (entry.kind == EntryKind::Folder) != item.dir {
                        return Ok(Reply::Error {
                            code: "changed".into(),
                            message: "来源类型已变化".into(),
                        });
                    }
                    item.id = entry.id;
                }
            }
            d.check_share_sources(&refs(&items)).await?;
            Reply::Checked(items)
        }
        Action::Create { items, days, auto } => {
            let expires = match days {
                None => Expiry::Forever,
                Some(1) => Expiry::Day,
                Some(7) => Expiry::Week,
                _ => {
                    return Ok(Reply::Error {
                        code: "invalid".into(),
                        message: "期限无效".into(),
                    });
                }
            };
            let r = d
                .create_share(
                    &refs(&items),
                    ShareOptions {
                        expires,
                        auto_fill: auto,
                    },
                )
                .await?;
            Reply::Detail(Detail {
                source: Source::Created {
                    id: r.id.as_str().into(),
                    count: r.item_count,
                    days,
                    expires_at: r.expires_at.map(|t| t.timestamp()),
                },
                url: Some(r.url),
                code: r.code,
                auto: Some(r.auto_fill),
            })
        }
        Action::Detail(id) => {
            let r = d.share_detail(&ShareId::parse(&id)?).await?;
            Reply::Detail(Detail {
                source: Source::Sent {
                    views: r.summary.views,
                    downloads: r.summary.downloads,
                    saves: r.summary.saves,
                    record: record(r.summary),
                },
                url: r.url,
                code: r.code,
                auto: r.auto_fill,
            })
        }
        Action::List(page) => {
            let r = d.list_shares(SharePage::new(page, 100)?).await?;
            Reply::List {
                total: r.total,
                records: r.items.into_iter().map(record).collect(),
            }
        }
        Action::Open {
            input,
            code,
            path,
            page,
        } => {
            let link = ShareLink::parse(&input, code.as_deref())?;
            let r = d
                .open_share(&link, &path, SharePage::new(page, 100)?)
                .await?;
            Reply::Folder {
                title: r.name,
                total: r.total,
                items: r
                    .items
                    .into_iter()
                    .map(|v| Node {
                        path: v.path,
                        name: v.name,
                        folder: v.kind == EntryKind::Folder,
                        size: v.size,
                    })
                    .collect(),
            }
        }
        Action::Cancel(ids) => {
            let ids = ids
                .iter()
                .map(|id| ShareId::parse(id))
                .collect::<Result<Vec<_>, _>>()?;
            let r = d.cancel_shares(&ids).await?;
            Reply::Cancelled(
                r.items
                    .into_iter()
                    .map(|v| (v.id.as_str().to_owned(), v.status))
                    .collect(),
            )
        }
    })
}
