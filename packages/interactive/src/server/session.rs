use super::{
    Backend,
    account::{self, Identity},
    browse,
};
use crate::protocol::{
    Account, Action, Event, LoginStatus, LoginToken, Operation, Request, Scope, View, Write,
    wire::{self, Command, Update},
};
use crate::queue::WriteReceipt;
use crate::store::InvalidRecord;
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
    pages: mpsc::Sender<browse::PageRequest>,
    handle: tokio::task::AbortHandle,
}

type Views = BTreeMap<u64, ActiveView>;

struct PendingLogin {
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
    let mut cached: Option<Result<crate::protocol::State, InvalidRecord>> = None;
    let mut query = crate::protocol::TaskQuery::default();
    let mut detail = None;
    let mut last_sent = tokio::time::Instant::now();
    let mut views = Views::new();
    let mut last_share = None;
    let mut tasks = JoinSet::new();
    let mut scans = JoinSet::<Event>::new();
    let mut qr: Option<mpsc::Receiver<Event>> = None;
    let mut login = JoinSet::new();
    let mut pending_login: Option<PendingLogin> = None;
    let (mut tx, mut events) = mpsc::channel::<Event>(32);
    while !*stopping.borrow_and_update() {
        let user = identity.borrow_and_update().clone();
        let reset = epoch != Some(user.epoch);
        if reset {
            query = Default::default();
            detail = None;
            tasks.abort_all();
            login = JoinSet::new();
            pending_login = None;
            qr = None;
            scans = JoinSet::new();
            plans = Plans(backend.queue.clone(), format!("{id}/{}", user.epoch));
            views.clear();
            last_share = None;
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
                            draft @ (Request::Prepare(_) | Request::PrepareShare{..} | Request::PrepareRuleEdit{..} | Request::PrepareConflict {..}) if user.cloud.is_some() => {
                                scans = JoinSet::new();
                                scans.spawn(preview(backend.queue.clone(), user, scope.clone(), draft));
                                continue;
                            }
                            Request::SaveLogin(id) => {
                                if let Some(current) = &mut pending_login
                                    && current.id == id
                                    && let Some(save) = current.save.take() {
                                    let _ = save.send(());
                                }
                                continue;
                            }
                            Request::LoginCancel => {
                                qr = None;
                                login = JoinSet::new();
                                pending_login = None;
                                continue;
                            }
                            Request::Login { id, .. } if matches!(user.status, Account::Invalid(_)) => {
                                Some(Event::Login { id, status: LoginStatus::Failed("当前账号不可用，请重试".into()) })
                            }
                            Request::Login { id, token } => {
                                let (save, confirmation) = oneshot::channel();
                                pending_login = Some(PendingLogin { id, manual: token.is_some(), save: Some(save) });
                                login = JoinSet::new();
                                let (tx, progress) = mpsc::channel(4);
                                qr = Some(progress);
                                login.spawn(start_login(backend.clone(), tx, id, confirmation, token,
                                    user.status == Account::Missing));
                                continue;
                            }
                            _ if user.cloud.is_none() => Some(Event::Error("请先登录".into())),
                            Request::Share{id,action} if user.cloud.is_some()=>{
                                // 同一连接、账号内只接受递增的操作号。重复帧不得重放写入。
                                if last_share.is_some_and(|last|last>=id){continue;}
                                last_share=Some(id);
                                let cloud=user.cloud.clone().unwrap();
                                let tx=tx.clone();
                                if tasks.len()>=64{Some(Event::Share{id,reply:crate::protocol::share::Reply::Error{code:"busy".into(),message:"会话忙，请稍后重试".into()}})}else{
                                tasks.spawn(async move{
                                    let reply=super::share::handle(cloud,action).await;
                                    let _=tx.send(Event::Share{id,reply}).await;
                                });
                                continue;
                                }
                            }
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
                    let Some(PendingLogin { id, manual, .. }) = pending_login.take() else { continue };
                    let result = match done {
                        Some(Ok(Ok((attempt, _permit)))) => {
                            if identity.borrow().epoch != user.epoch { continue; }
                            attempt.save().map_err(|_| "配置已变化或写入失败，请重试")
                        },
                        Some(Ok(Err(error))) if error.is::<LoginBusy>() => Err("另一终端正在登录，请稍后重试"),
                        _ if manual => Err("Token 验证失败，请检查凭据或网络后重试"),
                        _ => Err("登录失败或二维码已过期，请刷新重试"),
                    };
                    let status = match result {
                        Ok(changed) => LoginStatus::Saved { changed },
                        Err(message) => LoginStatus::Failed(message.into()),
                    };
                    Some(Event::Login { id, status })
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
                Some(Event::Login {
                    status: LoginStatus::Saved { .. },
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
                    && let Some(Ok(page)) = &mut cached
                {
                    for task in &mut page.tasks {
                        if let Some((_, bytes)) =
                            fingerprint.1.iter().find(|(id, _)| id == &task.id)
                        {
                            task.bytes = *bytes;
                        }
                    }
                } else {
                    let page = crate::store::blocking(|| {
                        backend.queue.page(&user.key, &query, detail.as_ref())
                    });
                    // 损坏的记录不能让会话反复断线。保留连接，仍可正常退出和停止服务。
                    cached = Some(match page {
                        Ok(page) => Ok(page),
                        Err(error) => Err(error.downcast::<InvalidRecord>()?),
                    });
                }
                let (account, state) = match cached.as_ref().unwrap() {
                    Ok(page) => (user.status, page.clone()),
                    Err(record) => (
                        Account::Invalid(record.to_string()),
                        crate::protocol::State::default(),
                    ),
                };
                last = Some(fingerprint);
                Event::Snapshot {
                    epoch: user.epoch,
                    account,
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
    id: u64,
    confirmation: oneshot::Receiver<()>,
    token: Option<LoginToken>,
    missing: bool,
) -> Result<(account::ConfigStoreLogin, tokio::sync::OwnedSemaphorePermit)> {
    let permit = timeout(Duration::from_millis(200), backend.login.acquire_owned())
        .await
        .map_err(|_| LoginBusy)??;
    let attempt = account::login(&backend.config, tx.clone(), id, token, missing).await?;
    // 客户端只会为仍在显示的这一次验证自动回执。取消、刷新或断线后不能写回旧结果。
    tx.send(Event::Login {
        id,
        status: LoginStatus::Verified,
    })
    .await?;
    timeout(Duration::from_secs(15), confirmation).await??;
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
        Request::PrepareRuleEdit { id, spec } => {
            queue
                .prepare_rule_edit(&user.key, &scope, cloud, id, spec)
                .await
        }
        Request::PrepareShare { draft, access } => {
            queue
                .prepare_share(&user.key, &scope, cloud, draft, access)
                .await
        }
        Request::Prepare(draft) => queue.prepare(&user.key, &scope, cloud, draft).await,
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
            folders_only,
            local_filter,
            order,
        } => {
            let directory = browse::Directory {
                id: directory_id,
                folders_only,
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
            let reply = local_filter.as_ref().map_or(view, |filter| filter.view);
            if active.query != query
                || active.directory != directory
                || (local_filter.is_some() && !matches!(query, View::Local(_)))
                || active
                    .pages
                    .try_send(browse::PageRequest { page, local_filter })
                    .is_err()
            {
                tx.try_send(Event::PageError {
                    view: reply,
                    message: "目录视图已变化或忙碌，请重试".into(),
                })?;
            }
        }
        Request::Quota => {
            let quota = user.quota.clone();
            tasks.spawn(async move {
                let result = quota.read(&queue, &key, &cloud).await;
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
        | Request::Share { .. }
        | Request::BackgroundPage(_)
        | Request::Tasks(_)
        | Request::PreviewPage { .. }
        | Request::Prepare(_)
        | Request::PrepareShare { .. }
        | Request::PrepareRuleEdit { .. }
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
            let accepted = result.is_ok();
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
        Request::Login { .. } | Request::LoginCancel | Request::SaveLogin(_) => unreachable!(),
    }
    Ok(())
}

fn write_feedback(write: &Write) -> Option<String> {
    match write {
        Write::EditRule { .. } => Some("已保存同步规则".into()),
        Write::CreateRule { .. } => Some("已创建同步规则".into()),
        Write::Rename { .. } | Write::Commit { .. } | Write::RecheckBackground { .. } => None,
        Write::ClearBackground { .. } => Some("已移除后台操作记录".into()),
        Write::SetLimit { limit, .. } => Some(format!("并行任务数已调整为 {limit}")),
        Write::Control { scope, action, .. } => Some(
            match action {
                Action::Pause if matches!(scope, Scope::Rule(_)) => "已暂停同步",
                Action::Resume if matches!(scope, Scope::Rule(_)) => "已恢复同步",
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
                Action::RunNow => "已安排立即同步",
                Action::Delete => "已删除同步规则",
            }
            .into(),
        ),
    }
}
