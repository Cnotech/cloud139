use super::*;
use crate::{paths::Guard, queue::Queue};
use cloud139::{Cloud139, Config};
use httpmock::prelude::*;
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

const COUNT: usize = 18;
const DEADLINE: Duration = Duration::from_secs(8);

async fn wait_for_download(
    mut socket: TcpStream,
    release: oneshot::Receiver<()>,
) -> anyhow::Result<()> {
    release.await?;
    socket
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndata")
        .await?;
    socket.shutdown().await?;
    Ok(())
}

async fn read_request(socket: &mut TcpStream) -> anyhow::Result<()> {
    let mut headers = Vec::new();
    let mut buffer = [0u8; 512];
    while headers.len() < 16_384 {
        let count = socket.read(&mut buffer).await?;
        anyhow::ensure!(count != 0, "下载连接提前结束");
        headers.extend_from_slice(&buffer[..count]);
        if headers.windows(4).any(|window| window == b"\r\n\r\n") {
            anyhow::ensure!(headers.starts_with(b"GET /held "), "只接受模拟下载请求");
            return Ok(());
        }
    }
    anyhow::bail!("模拟下载请求头过长")
}

async fn release_handles(
    ready: &mut mpsc::Receiver<oneshot::Sender<()>>,
    number: usize,
) -> anyhow::Result<Vec<oneshot::Sender<()>>> {
    let mut pending = Vec::with_capacity(number);
    for _ in 0..number {
        pending.push(
            tokio::time::timeout(DEADLINE, ready.recv())
                .await?
                .ok_or_else(|| anyhow::anyhow!("模拟下载服务已停止"))?,
        );
    }
    Ok(pending)
}

async fn wait_done(queue: &Queue, count: usize) -> anyhow::Result<()> {
    tokio::time::timeout(DEADLINE, async {
        loop {
            let state = queue.state_for_test("mock-user")?;
            if let Some(task) = state
                .tasks
                .iter()
                .find(|task| matches!(task.status, Status::Failed | Status::Unknown))
            {
                anyhow::bail!("任务未确认：{}", task.detail);
            }
            if state
                .tasks
                .iter()
                .filter(|task| task.status == Status::Done)
                .count()
                == count
            {
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?
}

fn running(queue: &Queue) -> anyhow::Result<usize> {
    Ok(queue
        .state_for_test("mock-user")?
        .tasks
        .iter()
        .filter(|task| task.status == Status::Running)
        .count())
}

fn limit(queue: &Queue, value: u8) -> anyhow::Result<()> {
    let state = queue.state_for_test("mock-user")?;
    queue.write(
        "mock-user",
        "limit-client",
        &format!("limit-{value}"),
        Write::SetLimit {
            limit: value,
            revision: state.revision,
        },
    )?;
    Ok(())
}

#[tokio::test]
async fn concurrent_downloads_raise_limit_then_drain_without_interrupting_inflight()
-> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/held", listener.local_addr()?);
    let (tx, mut ready) = mpsc::channel(COUNT);
    let listener = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let notices = tx.clone();
            tokio::spawn(async move {
                read_request(&mut socket).await?;
                let (send, receive) = oneshot::channel();
                notices.send(send).await?;
                wait_for_download(socket, receive).await
            });
        }
    });

    let mock = MockServer::start();
    let documents = (0..COUNT)
        .map(|i| json!({"fileId":format!("id-{i}"),"name":format!("项目-{i:02}.txt"),"type":"file","size":4}))
        .collect::<Vec<_>>();
    let _files = mock.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":documents,"nextPageCursor":""}}));
    });
    let requests = mock.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(json!({"success":true,"data":{"url":url}}));
    });
    let mut config = Config::default();
    config.account = "mock-user".into();
    config.authorization = "mock-auth".into();
    config.personal_cloud_host = Some(mock.base_url());
    let cloud = Cloud139::new(config)?;

    let temp = tempfile::tempdir()?;
    let db = temp.path().join("state.sqlite");
    let target = temp.path().join("下载");
    std::fs::create_dir(&target)?;
    let target = target.canonicalize()?;
    let guard = Guard::new(vec![db.clone()])?;
    let queue = Queue::open(&db, guard.clone())?;
    let sources = (0..COUNT)
        .map(|i| Item {
            path: format!("/项目-{i:02}.txt"),
            id: format!("id-{i}"),
            ..Item::default()
        })
        .collect();
    let draft = Draft {
        op: Operation::Download,
        sources,
        target: target.to_string_lossy().into(),
    };
    let plan = queue
        .prepare("mock-user", "transfer-client", cloud.clone(), draft)
        .await?;
    assert_eq!(plan.rows.len(), COUNT);
    queue.write(
        "mock-user",
        "transfer-client",
        "confirm-downloads",
        Write::Commit {
            plan: plan.id,
            decisions: vec![Decision::Apply; COUNT],
        },
    )?;

    assert_eq!(queue.state_for_test("mock-user")?.limit, 5);
    queue.tick("mock-user", cloud.clone()).await?;
    let mut inflight = release_handles(&mut ready, 5).await?;
    assert_eq!(running(&queue)?, 5);
    queue.tick("mock-user", cloud.clone()).await?;
    assert!(ready.try_recv().is_err());

    limit(&queue, 16)?;
    queue.tick("mock-user", cloud.clone()).await?;
    inflight.extend(release_handles(&mut ready, 11).await?);
    assert_eq!(running(&queue)?, 16);

    limit(&queue, 1)?;
    queue.tick("mock-user", cloud.clone()).await?;
    assert_eq!(running(&queue)?, 16);
    assert!(ready.try_recv().is_err());
    let last = inflight.pop().unwrap();
    for release in inflight {
        release
            .send(())
            .map_err(|_| anyhow::anyhow!("降限不得中断在途下载"))?;
    }
    wait_done(&queue, 15).await?;
    assert_eq!(running(&queue)?, 1);
    queue.tick("mock-user", cloud.clone()).await?;
    assert!(ready.try_recv().is_err());
    last.send(())
        .map_err(|_| anyhow::anyhow!("降限不得中断最后一个在途下载"))?;
    wait_done(&queue, 16).await?;

    for completed in 17..=COUNT {
        queue.tick("mock-user", cloud.clone()).await?;
        let one = release_handles(&mut ready, 1).await?.pop().unwrap();
        assert_eq!(running(&queue)?, 1);
        queue.tick("mock-user", cloud.clone()).await?;
        assert!(ready.try_recv().is_err());
        one.send(())
            .map_err(|_| anyhow::anyhow!("后续串行下载意外断开"))?;
        wait_done(&queue, completed).await?;
    }
    assert_eq!(std::fs::read_dir(&target)?.count(), COUNT);
    for i in 0..COUNT {
        assert_eq!(
            std::fs::read(target.join(format!("项目-{i:02}.txt")))?,
            b"data"
        );
    }
    requests.assert_calls(COUNT);
    assert_eq!(
        Queue::open(&db, guard)?.state_for_test("mock-user")?.limit,
        1
    );
    listener.abort();
    Ok(())
}
