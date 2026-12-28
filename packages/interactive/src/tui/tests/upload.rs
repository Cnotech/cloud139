use super::*;
use crate::{paths::Guard, queue::Queue};
use cloud139::{Cloud139, Config};
use httpmock::prelude::*;
use serde_json::json;

#[tokio::test]
async fn remote_upload_cancellation_and_confirmation_use_service_file() -> anyhow::Result<()> {
    let mock = MockServer::start();
    let _listing = mock.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[],"nextPageCursor":""}}));
    });
    let create = mock.mock(|when, then| {
        when.method(POST)
            .path("/file/create")
            .json_body_includes(r#"{"name":"中文 上传.txt","parentFileId":"/"}"#);
        then.json_body(json!({
            "success":true,"data":{
                "fileId":"new-file","fileName":"中文 上传.txt","uploadId":"fixture-upload",
                "partInfos":[{"partNumber":1,"uploadUrl":mock.url("/upload-part")}]
            }
        }));
    });
    let part = mock.mock(|when, then| {
        when.method(PUT)
            .path("/upload-part")
            .body("service fixture contents");
        then.status(200).header("etag", "fixture-etag");
    });
    let complete = mock.mock(|when, then| {
        when.method(POST).path("/file/complete");
        then.json_body(json!({"success":true}));
    });
    let mut config = Config::default();
    config.account = "mock-account".into();
    config.authorization = "mock-auth".into();
    config.personal_cloud_host = Some(mock.base_url());
    let cloud = Cloud139::new(config)?;

    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state.sqlite");
    let queue = Queue::open(&state, Guard::new(vec![state.clone()])?)?;
    let service_dir = dir.path().join("服务主机");
    let client_dir = dir.path().join("客户端");
    std::fs::create_dir_all(&service_dir)?;
    std::fs::create_dir_all(&client_dir)?;
    let service_dir = service_dir.canonicalize()?;
    let service_file = service_dir.join("中文 上传.txt");
    let client_file = client_dir.join("中文 上传.txt");
    std::fs::write(&service_file, b"service fixture contents")?;
    std::fs::write(&client_file, b"client fixture contents")?;
    let mut app = online(false);
    let file_view = app.files.id;
    page(&mut app, file_view, 1, vec![], false);
    app.take_requests();

    for confirm in [false, true] {
        key(&mut app, KeyCode::Char('u'));
        let requests = app.take_requests();
        let [
            Request::Browse {
                view,
                query: View::Local(default_dir),
                page: 1,
                directory_id: None,
                ..
            },
        ] = requests.as_slice()
        else {
            anyhow::bail!("应使用服务主机的默认目录");
        };
        assert!(default_dir.is_empty());
        app.receive(Event::Page {
            view: *view,
            path: service_dir.to_string_lossy().into(),
            page: 1,
            items: vec![Item {
                id: service_file.to_string_lossy().into(),
                path: service_file.to_string_lossy().into(),
                name: "中文 上传.txt".into(),
                size: Some(24),
                ..Item::default()
            }],
            more: false,
            total: Some(1),
        });
        key(&mut app, KeyCode::Down);
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::F(9));
        let requests = app.take_requests();
        let [Request::Prepare(draft)] = requests.as_slice() else {
            anyhow::bail!("选择后应先发送预览请求");
        };
        assert_eq!(draft.op, Operation::Upload);
        assert_eq!(draft.sources.len(), 1);
        assert_eq!(draft.sources[0].path, service_file.to_string_lossy());
        let plan = queue
            .prepare("mock-account", "session", cloud.clone(), draft.clone())
            .await?;
        create.assert_calls(0);
        part.assert_calls(0);
        complete.assert_calls(0);
        assert_eq!(plan.rows[0].target, "/中文 上传.txt");
        app.receive(Event::Preview(plan));
        let text = cells(&render(&mut app, 80, 24));
        assert!(
            !text.contains("退格")
                && text.contains("b上一步")
                && text.contains("t更改目标")
                && text.contains("上传1项")
        );
        assert!(
            !app.hits
                .iter()
                .any(|(_, h)| *h == Hit::Key(KeyCode::Backspace))
        );
        if confirm {
            key(&mut app, KeyCode::Right);
            key(&mut app, KeyCode::Right);
            key(&mut app, KeyCode::Right);
            key(&mut app, KeyCode::Enter);
            let requests = app.take_requests();
            let [Request::Write { id, write }] = requests.as_slice() else {
                anyhow::bail!("确认应仅提交一次");
            };
            let accepted = queue.write("mock-account", "session", id, write.clone())?;
            assert_eq!(
                queue.write("mock-account", "session", id, write.clone())?,
                accepted
            );
            app.receive(Event::Receipt {
                background: None,
                id: id.clone(),
                accepted: true,
                message: "已接收批次 test-id".into(),
            });
            assert!(cells(&render(&mut app, 80, 24)).contains("已提交1个上传任务"));
        } else {
            key(&mut app, KeyCode::Enter);
            let requests = app.take_requests();
            let [Request::Discard(id)] = requests.as_slice() else {
                anyhow::bail!("默认按钮应放弃预览");
            };
            queue.discard("mock-account", "session", id)?;
            assert!(queue.state_for_test("mock-account")?.tasks.is_empty());
        }
    }
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            queue.tick("mock-account", cloud.clone()).await?;
            let state = queue.state_for_test("mock-account")?;
            let [task] = state.tasks.as_slice() else {
                anyhow::bail!("应只存在一个上传项")
            };
            match task.status {
                Status::Done => break Ok::<_, anyhow::Error>(()),
                Status::Failed | Status::Unknown => anyhow::bail!(
                    "上传未确认：{}，各端点请求次数：{}/{}/{}",
                    task.detail,
                    create.calls(),
                    part.calls(),
                    complete.calls()
                ),
                _ => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        }
    })
    .await??;
    create.assert_calls(1);
    part.assert_calls(1);
    complete.assert_calls(1);
    assert_eq!(std::fs::read(client_file)?, b"client fixture contents");
    Ok(())
}
