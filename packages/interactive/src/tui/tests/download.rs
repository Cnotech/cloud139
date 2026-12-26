use super::*;

#[tokio::test]
async fn remote_download_review_cancellation_and_commit_use_service_target() -> anyhow::Result<()> {
    use crate::{paths::Guard, queue::Queue};
    use cloud139::{Cloud139, Config};
    use httpmock::prelude::*;
    use serde_json::json;

    let cloud_fixture = MockServer::start();
    let listing = cloud_fixture.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"file","name":"中文 文件.txt","type":"file","size":4}
        ]}}));
    });
    let blob = cloud_fixture.url("/payload");
    let link = cloud_fixture.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(json!({"success":true,"data":{"url":blob}}));
    });
    let content = cloud_fixture.mock(|when, then| {
        when.method(GET).path("/payload");
        then.body("data");
    });
    let mut config = Config::default();
    config.account = "mock-account".into();
    config.authorization = "mock-auth".into();
    config.personal_cloud_host = Some(cloud_fixture.base_url());
    let cloud = Cloud139::new(config)?;

    let root = tempfile::tempdir()?;
    let service_dir = root.path().join("服务主机").join("保存目录");
    let client_dir = root.path().join("客户机").join("保存目录");
    std::fs::create_dir_all(&service_dir)?;
    std::fs::create_dir_all(&client_dir)?;
    let service_dir = service_dir.canonicalize()?;
    let client_target = client_dir.join("中文 文件.txt");
    std::fs::write(&client_target, b"original")?;
    let queue = Queue::open(&root.path().join("queue.sqlite"), Guard::new(vec![])?)?;
    let mut app = online(false);
    let view = app.files.id;
    page(
        &mut app,
        view,
        1,
        vec![Item {
            id: "file".into(),
            path: "/中文 文件.txt".into(),
            name: "中文 文件.txt".into(),
            size: Some(4),
            ..Item::default()
        }],
        false,
    );
    app.take_requests();
    key(&mut app, KeyCode::Char(' '));
    for confirm in [false, true] {
        key(&mut app, KeyCode::Char('d'));
        let requests = app.take_requests();
        let [
            Request::Browse {
                view,
                query: View::Local(start),
                page: 1,
                directory_id: None,
                ..
            },
        ] = requests.as_slice()
        else {
            anyhow::bail!("选择器应使用服务主机的默认路径");
        };
        assert!(start.is_empty());
        app.receive(Event::Page {
            view: *view,
            path: service_dir.to_string_lossy().into(),
            page: 1,
            items: Vec::new(),
            more: false,
            total: None,
        });
        key(&mut app, KeyCode::F(9));
        let requests = app.take_requests();
        let [Request::Prepare(draft)] = requests.as_slice() else {
            anyhow::bail!("选定保存目录后应生成预览");
        };
        assert_eq!(draft.target, service_dir.to_string_lossy());
        let plan = queue
            .prepare("mock-account", "client", cloud.clone(), draft.clone())
            .await?;
        assert_eq!(plan.rows.len(), 1);
        assert_eq!(plan.rows[0].decision, Decision::Apply);
        app.receive(Event::Preview(plan));
        assert_eq!(link.calls(), 0);
        assert_eq!(content.calls(), 0);
        if confirm {
            key(&mut app, KeyCode::Right);
            key(&mut app, KeyCode::Enter);
            let requests = app.take_requests();
            let [Request::Write { id, write }] = requests.as_slice() else {
                anyhow::bail!("明确确认后应提交一个请求");
            };
            let receipt = queue.write("mock-account", "client", id, write.clone())?;
            assert_eq!(
                queue.write("mock-account", "client", id, write.clone())?,
                receipt
            );
        } else {
            key(&mut app, KeyCode::Esc);
            let requests = app.take_requests();
            let [Request::Discard(id)] = requests.as_slice() else {
                anyhow::bail!("取消操作应放弃计划");
            };
            queue.discard("mock-account", "client", id)?;
            assert!(queue.state_for_test("mock-account")?.tasks.is_empty());
            assert!(!service_dir.join("中文 文件.txt").exists());
        }
    }
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            queue.tick("mock-account", cloud.clone()).await?;
            let state = queue.state_for_test("mock-account")?;
            let [task] = state.tasks.as_slice() else {
                anyhow::bail!("应只存在一个下载子项")
            };
            match task.status {
                Status::Done => break Ok::<_, anyhow::Error>(()),
                Status::Failed | Status::Unknown => {
                    anyhow::bail!("下载未确认：{}", task.detail);
                }
                _ => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        }
    })
    .await??;
    assert_eq!(std::fs::read(service_dir.join("中文 文件.txt"))?, b"data");
    assert_eq!(std::fs::read(client_target)?, b"original");
    assert_eq!(link.calls(), 1);
    assert_eq!(content.calls(), 1);
    assert!(listing.calls() > 0);
    Ok(())
}
