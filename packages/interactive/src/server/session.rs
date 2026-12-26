use super::{
    Backend,
    account::{self, Identity},
    browse,
};
use crate::protocol::{
    Account, Action, Event, LoginToken, Operation, ReloginStatus, Request, Scope, View, Write,
    wire::{self, Command, Update},
};
use crate::queue::WriteReceipt;
use anyhow::{Result, ensure};
use std::{collections::BTreeMap, time::Duration};
use tokio::{
    net::TcpStream,
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
    time::{MissedTickBehavior, interval, timeout},
};

struct ActiveView {
    query: View,
    directory: browse::Directory,
    pages: mpsc::Sender<u32>,
    handle: tokio::task::AbortHandle,
}

type Views = BTreeMap<u64, ActiveView>;

struct Relogin {
    id: u64,
    manual: bool,
    save: Option<oneshot::Sender<()>>,
}

// 只回收未确认的预览。已持久化的任务与连接生命周期无关。
struct Plans(crate::queue::Queue, String);

impl Drop for Plans {
    fn drop(&mut self) {
        self.0.discard_session(&self.1);
    }
}

pub(super) async fn serve(
    socket: TcpStream,
    backend: Backend,
    mut identity: watch::Receiver<Identity>,
    id: String,
) -> Result<()> {
    let (mut reader, mut writer) = socket.into_split();
    let mut io = JoinSet::new();
    let (input, mut requests) = mpsc::channel(16);
    let input_task = io.spawn(async move {
        while let Ok(command) = wire::read::<Command>(&mut reader).await {
            if input.send(command).await.is_err() {
                break;
            }
        }
    });
    let (outbox, mut updates) = mpsc::channel::<Update>(16);
    io.spawn(async move {
        while let Some(update) = updates.recv().await {
            if !matches!(
                timeout(Duration::from_secs(10), wire::send(&mut writer, &update)).await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    });
    let mut stopping = backend.shutdown.subscribe();
    let mut revision = 0;
    let mut plans = Plans(backend.queue.clone(), String::new());
    let mut epoch = None;
    let mut pulse = interval(Duration::from_millis(350));
    pulse.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut last = None;
    let mut cached: Option<crate::protocol::State> = None;
    let mut query = crate::protocol::TaskQuery::default();
    let mut detail = None;
    let mut last_sent = tokio::time::Instant::now();
    let mut views = Views::new();
    let mut tasks = JoinSet::new();
    let mut scans = JoinSet::<Event>::new();
    let mut qr: Option<mpsc::Receiver<Event>> = None;
    let mut login = JoinSet::new();
    let mut relogin: Option<Relogin> = None;
    let (mut tx, mut events) = mpsc::channel::<Event>(32);
    while !*stopping.borrow_and_update() {
        let user = identity.borrow_and_update().clone();
        let reset = epoch != Some(user.epoch);
        if reset {
            query = Default::default();
            detail = None;
            tasks.abort_all();
            login = JoinSet::new();
            relogin = None;
            qr = None;
            scans = JoinSet::new();
            plans = Plans(backend.queue.clone(), format!("{id}/{}", user.epoch));
            views.clear();
            (tx, events) = mpsc::channel(32);
            epoch = Some(user.epoch);
        }
        let scope = &plans.1;
        let event = if reset {
            None
        } else {
            tokio::select! {
                biased;
                // 读端关闭后先处理完已经收到的命令，写端失败则直接断开。
                _ = stopping.changed() => break,
                _ = outbox.closed() => break,
                result = identity.changed() => { if result.is_err() { break; } continue; }
                req = requests.recv() => {
                    let Some(cmd) = req else { break };
                    // 停止请求只作用于已认证的当前服务实例，与云盘账号的登录状态无关。
                    if matches!(cmd.request, Request::Shutdown) {
                        backend.shutdown.send_replace(true);
                        break;
                    }
                    if cmd.epoch != user.epoch {
                        Some(Event::Error("账号已变化，请刷新后重试".into()))
                    } else {
                        match cmd.request {
                            Request::BackgroundPage(next) if user.cloud.is_some() => {
                                detail = next;
                                last = None;
                                None
                            }
                            Request::Tasks(next) if user.cloud.is_some() => {
                                query = next;
                                last = None;
                                None
                            }
                            Request::PreviewPage {plan,offset} if user.cloud.is_some() => {
                                Some(match backend.queue.preview_page(&user.key,scope,&plan,offset) {
                                    Ok(rows)=>Event::PreviewPage{plan,offset,rows},
                                    Err(e)=>Event::Error(e.to_string())
                                })
                            }
                            Request::CancelPrepare => {
                                scans = JoinSet::new();
                                backend.queue.discard_session(scope);
                                Some(Event::PrepareCancelled)
                            }
                            draft @ (Request::Prepare(_) | Request::PrepareConflict {..}) if user.cloud.is_some() => {
                                scans = JoinSet::new();
                                scans.spawn(preview(backend.queue.clone(), user, scope.clone(), draft));
                                continue;
                            }
                            Request::SaveLogin(id) => {
                                if let Some(current) = &mut relogin
                                    && current.id == id
                                    && let Some(save) = current.save.take() {
                                    let _ = save.send(());
                                }
                                continue;
                            }
                            Request::LoginCancel => {
                                qr = None;
                                login = JoinSet::new();
                                if relogin.take().is_some() { continue; }
                                Some(Event::Login { url: None, message: "扫码已取消".into() })
                            }
                            Request::Login { id, .. } if matches!(user.status, Account::Invalid(_)) => {
                                Some(Event::Relogin { id, status: ReloginStatus::Failed("当前账号不可用，请重试".into()) })
                            }
                            Request::Relogin { id, .. } if user.status != Account::Ready => {
                                Some(Event::Relogin { id, status: ReloginStatus::Failed("当前账号不可用，请重试".into()) })
                            }
                            Request::LoginStart if !matches!(user.status, Account::Missing | Account::Expired) => {
                                Some(Event::Error("当前账号无法发起扫码".into()))
                            }
                            request @ (Request::LoginStart | Request::Relogin { .. } | Request::Login { .. }) => {
                                let progress_events = matches!(request, Request::Login { .. });
                                let (confirmation, token) = match request {
                                    Request::Login {id, token} | Request::Relogin {id, token} => {
                                        let (save, rx) = oneshot::channel();
                                        relogin = Some(Relogin {id, manual: token.is_some(), save: Some(save)});
                                        (Some((id, rx)), token)
                                    }
                                    _ => (None, None),
                                };
                                login = JoinSet::new();
                                let (tx, progress) = mpsc::channel(4);
                                qr = Some(progress);
                                login.spawn(start_login(backend.clone(), tx, confirmation, token,
                                    progress_events, user.status == Account::Missing));
                                continue;
                            }
                            _ if user.cloud.is_none() => Some(Event::Error("请先登录".into())),
                            request => {
                                dispatch(request, &backend, &user, scope, &mut views, &mut tasks, &tx)?;
                                continue;
                            }
                        }
                    }
                }
                event = async {
                    match &mut qr {
                        Some(rx) => rx.recv().await,
                        None => std::future::pending().await,
                    }
                } => {
                    if event.is_none() { qr = None; continue; }
                    event
                }
                done = scans.join_next(), if !scans.is_empty() => {
                    Some(done.unwrap().unwrap_or_else(|_| Event::Error("预览被中断，请重试".into())))
                }
                done = login.join_next(), if !login.is_empty() => {
                    qr = None;
                    let result = match done {
                        Some(Ok(Ok((attempt, _permit)))) => {
                            if identity.borrow().epoch != user.epoch { continue; }
                            attempt.save().map_err(|_| "配置已变化或写入失败，请重试")
                        },
                        Some(Ok(Err(error))) if error.is::<LoginBusy>() => Err("另一终端正在登录，请稍后重试"),
                        _ if relogin.as_ref().is_some_and(|login| login.manual) => Err("Token 验证失败，请检查凭据或网络后重试"),
                        _ => Err("登录失败或二维码已过期，请刷新重试"),
                    };
                    Some(if let Some(Relogin {id, ..}) = relogin.take() {
                        let status = match result {
                            Ok(changed) => ReloginStatus::Saved { changed },
                            Err(message) => ReloginStatus::Failed(message.into()),
                        };
                        Event::Relogin { id, status }
                    } else {
                        let message = result.map_or_else(|error| error, |_| "已登录，正在核验账号");
                        Event::Login { url: None, message: message.into() }
                    })
                }
                _ = tasks.join_next(), if !tasks.is_empty() => continue,
                event = events.recv() => event,
                _ = pulse.tick() => None,
            }
        };
        // 保存回执必须在新账号快照前送达，即使监视器已读到新配置。
        if identity.borrow().epoch != user.epoch
            && !matches!(
                event,
                Some(Event::Relogin {
                    status: ReloginStatus::Saved { .. },
                    ..
                })
            )
        {
            continue;
        }
        let event = if let Some(event) = event {
            event
        } else {
            let fingerprint = crate::store::blocking(|| backend.queue.stamp())?;
            if !reset && last.as_ref() == Some(&fingerprint) {
                if last_sent.elapsed() < Duration::from_secs(5) {
                    continue;
                }
                Event::Heartbeat
            } else {
                // 仅字节进度变化时复用当前页，不重读数据库。切换账号、页码或筛选必须重新查询。
                if !reset
                    && last
                        .as_ref()
                        .is_some_and(|(version, _)| *version == fingerprint.0)
                    && let Some(page) = &mut cached
                {
                    for task in &mut page.tasks {
                        if let Some((_, bytes)) =
                            fingerprint.1.iter().find(|(id, _)| id == &task.id)
                        {
                            task.bytes = *bytes;
                        }
                    }
                } else {
                    cached = Some(crate::store::blocking(|| {
                        backend.queue.page(&user.key, &query, detail.as_ref())
                    })?);
                }
                let state = cached.as_ref().unwrap().clone();
                last = Some(fingerprint);
                Event::Snapshot {
                    epoch: user.epoch,
                    account: user.status,
                    username: user
                        .cloud
                        .as_ref()
                        .and_then(cloud139::Cloud139::display_account),
                    state,
                }
            }
        };
        revision += 1;
        last_sent = tokio::time::Instant::now();
        outbox
            .try_send(Update {
                revision,
                epoch: user.epoch,
                event,
            })
            .map_err(|_| anyhow::anyhow!("会话读取过慢，请重连"))?;
    }
    // 通知所有会话正常停服，避免自动连接将有意停止误判为网络故障。
    if *stopping.borrow() {
        let epoch = identity.borrow().epoch;
        let _ = outbox
            .send(Update {
                revision: revision + 1,
                epoch,
                event: Event::ServerStopping,
            })
            .await;
    }
    // 清理会话拥有的工作，已提交的队列任务由服务统一收尾。
    input_task.abort();
    tasks.shutdown().await;
    scans.shutdown().await;
    login.shutdown().await;
    drop(plans);
    drop(outbox);
    let _ = timeout(Duration::from_secs(1), async {
        while io.join_next().await.is_some() {}
    })
    .await;
    Ok(())
}

#[derive(Debug)]
struct LoginBusy;

impl std::fmt::Display for LoginBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("另一终端正在登录")
    }
}
impl std::error::Error for LoginBusy {}

async fn start_login(
    backend: Backend,
    tx: mpsc::Sender<Event>,
    confirmation: Option<(u64, oneshot::Receiver<()>)>,
    token: Option<LoginToken>,
    progress_events: bool,
    missing: bool,
) -> Result<(account::ConfigStoreLogin, tokio::sync::OwnedSemaphorePermit)> {
    let permit = timeout(Duration::from_millis(200), backend.login.acquire_owned())
        .await
        .map_err(|_| LoginBusy)??;
    let id = confirmation.as_ref().map(|(id, _)| *id);
    let attempt = account::login(
        &backend.config,
        tx.clone(),
        id,
        token,
        progress_events,
        missing,
    )
    .await?;
    // 客户端只会为仍在显示的这一次验证自动回执。取消、刷新或断线后不能写回旧结果。
    if let Some((id, rx)) = confirmation {
        tx.send(Event::Relogin {
            id,
            status: ReloginStatus::Verified,
        })
        .await?;
        timeout(Duration::from_secs(15), rx).await??;
    }
    Ok((attempt, permit))
}

async fn preview(
    queue: crate::queue::Queue,
    user: Identity,
    scope: String,
    request: Request,
) -> Event {
    let Some(cloud) = user.cloud else {
        return Event::Error("请先登录".into());
    };
    let mkdir = matches!(&request, Request::Prepare(draft) if draft.op == Operation::Mkdir);
    let plan = match request {
        Request::Prepare(mut draft) => {
            if browse::identify(&cloud, &mut draft).await.is_err() {
                return Event::Error("搜索结果无法唯一定位或已变化，请进入所在目录刷新".into());
            }
            queue.prepare(&user.key, &scope, cloud, draft).await
        }
        Request::PrepareConflict { task } => {
            queue
                .prepare_conflict(&user.key, &scope, cloud, &task)
                .await
        }
        _ => unreachable!(),
    };
    match plan {
        Ok(plan) => Event::Preview(plan),
        Err(e) if mkdir => Event::Error(format!("创建前检查失败，{e}")),
        Err(e) => Event::Error(format!("预览失败，{e}")),
    }
}

fn dispatch(
    request: Request,
    backend: &Backend,
    user: &Identity,
    session: &str,
    views: &mut Views,
    tasks: &mut JoinSet<()>,
    tx: &mpsc::Sender<Event>,
) -> Result<()> {
    let cloud = user.cloud.clone().unwrap();
    let queue = backend.queue.clone();
    let key = user.key.clone();
    let tx = tx.clone();
    ensure!(tasks.len() < 64, "会话请求过多");
    match request {
        Request::Browse {
            view,
            query,
            page,
            directory_id,
            order,
        } => {
            let directory = browse::Directory {
                id: directory_id,
                order,
            };
            if !views.contains_key(&view) {
                if views.len() >= 32
                    && let Some((_, old)) = views.pop_first()
                {
                    old.handle.abort();
                }
                let (send, recv) = mpsc::channel(2);
                let handle = tasks.spawn(browse::serve(
                    view,
                    query.clone(),
                    directory.clone(),
                    cloud,
                    backend.guard.clone(),
                    recv,
                    tx.clone(),
                ));
                views.insert(
                    view,
                    ActiveView {
                        query: query.clone(),
                        directory: directory.clone(),
                        pages: send,
                        handle,
                    },
                );
            }
            let active = &views[&view];
            if active.query != query || active.directory != directory || active.pages.is_closed() {
                tx.try_send(Event::PageError {
                    view,
                    message: "目录视图已变化，请刷新".into(),
                })?;
            } else {
                let _ = active.pages.try_send(page);
            }
        }
        Request::Quota => {
            tasks.spawn(async move {
                #[cfg(not(any(test, feature = "offline-tui")))]
                let result = cloud.quota().await;
                #[cfg(any(test, feature = "offline-tui"))]
                let result = cloud.quota_at(&account::mock().unwrap_or_default()).await;
                if let Ok(q) = result {
                    let _ = tx
                        .send(Event::Quota {
                            used: q.used_bytes,
                            total: q.total_bytes,
                        })
                        .await;
                }
            });
        }
        Request::Shutdown
        | Request::BackgroundPage(_)
        | Request::Tasks(_)
        | Request::PreviewPage { .. }
        | Request::Prepare(_)
        | Request::PrepareConflict { .. }
        | Request::CancelPrepare => {
            unreachable!()
        }
        Request::Discard(plan) => queue.discard(&key, session, &plan)?,
        request @ (Request::Write { .. } | Request::Lookup(_)) => {
            let (id, result) = match request {
                Request::Write { id, write } => {
                    let feedback = write_feedback(&write);
                    let result = crate::store::blocking(|| queue.write(&key, session, &id, write))
                        .map(|receipt| feedback.map(WriteReceipt::Message).unwrap_or(receipt))
                        .map_err(|e| format!("没有提交，{e}"));
                    (id, result)
                }
                Request::Lookup(id) => {
                    let result = queue
                        .lookup(&key, &id)
                        .map_err(|_| "没有找到回执，请重新预览，未重复提交".to_owned());
                    (id, result)
                }
                _ => unreachable!(),
            };
            let accepted = Some(result.is_ok());
            let (message, background) = match result {
                Ok(WriteReceipt::Background(job)) => {
                    (String::new(), Some(queue.background(&key, &job)?))
                }
                Ok(WriteReceipt::Message(message)) | Err(message) => (message, None),
            };
            tx.try_send(Event::Receipt {
                id,
                accepted,
                background,
                message,
            })?;
        }
        Request::LoginStart
        | Request::Login { .. }
        | Request::LoginCancel
        | Request::Relogin { .. }
        | Request::SaveLogin(_) => {
            tx.try_send(Event::Error("当前账号无法发起扫码".into()))?;
        }
    }
    Ok(())
}

fn write_feedback(write: &Write) -> Option<String> {
    match write {
        Write::Rename { .. } | Write::Commit { .. } | Write::RecheckBackground { .. } => None,
        Write::ClearBackground { .. } => Some("已移除后台操作记录".into()),
        Write::SetLimit { limit, .. } => Some(format!("并行任务数已调整为 {limit}")),
        Write::Control { scope, action, .. } => Some(
            match action {
                Action::Pause if matches!(scope, Scope::Rule(_)) => "已暂停同步规则",
                Action::Resume if matches!(scope, Scope::Rule(_)) => "已启用同步规则",
                Action::Pause => "已提交暂停请求",
                Action::Resume => "已提交继续请求",
                Action::Cancel => "已提交取消请求",
                Action::Retry => "已提交重试请求",
                Action::Up => "已提交上移请求",
                Action::Down => "已提交下移请求",
                Action::Recheck => "已提交复查请求",
                Action::Forget => "已结束跟踪",
                Action::Release => "已解除占用",
                Action::Clear if matches!(scope, Scope::Task(_)) => "已移除任务记录",
                Action::Clear => "已清除已完成记录",
                Action::RunNow => "已提交同步请求",
                Action::Delete => "已删除同步规则",
            }
            .into(),
        ),
    }
}
