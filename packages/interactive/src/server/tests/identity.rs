use super::{sessions::Session, *};
use crate::protocol::{LoginToken, ReloginStatus};
use cloud139::ConfigStore;

const TOKEN: &str = "dGVzdDphbGljZTp0ZXN0fG1vY2t8dG9rZW58NDEwMjQ0NDgwMDAwMA==";

fn identity_server(server: &MockServer) -> LocalOrigin {
    let origin = LocalOrigin::new(server);
    server.mock(|when, then| {
        when.path("/user/status/query");
        then.json_body(json!({"success":true,"data":{"userDomainId":"domain"}}));
    });
    server.mock(|when, then| {
        when.path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    server.mock(|when,then|{
        when.path("/user/route/qryRoutePolicy");
        let routes=json!([{"modName":"personal","httpsUrl":server.base_url()},{"modName":"search","httpsUrl":server.url("/search/")}]);
        then.json_body(json!({"code":"0000","message":"","success":true,"data":{"routePolicyList":routes}}));
    });
    origin
}

fn config(server: &MockServer) -> Result<Config> {
    let mut config = cloud139::auth::parse_login_token(TOKEN)?;
    config.personal_cloud_host = Some(server.base_url());
    config.custom_upload_part_size = 8388608;
    Ok(config)
}

#[tokio::test]
async fn verified_relogin_only_saves_the_current_attempt_and_preserves_options() -> Result<()> {
    let server = MockServer::start();
    let _origin = identity_server(&server);
    let mut session = Session::open(&server).await?;
    let store = ConfigStore::new(&session.backend.config);
    let mut previous = config(&server)?;
    previous.account = "previous".into();
    store.overwrite(&previous)?;
    let original = std::fs::read(&session.backend.config)?;
    for id in 1..=4 {
        let login = Request::Relogin {
            id,
            token: Some(LoginToken(TOKEN.into())),
        };
        assert!(
            matches!(session.request(login).await?,Event::Relogin{id:i,status:ReloginStatus::Verified} if i==id)
        );
        session.send(Request::SaveLogin(id - 1)).await?;
        assert!(matches!(
            session.request(Request::Lookup("barrier".into())).await?,
            Event::Receipt {
                accepted: Some(false),
                ..
            }
        ));
        if id <= 3 {
            assert_eq!(std::fs::read(&session.backend.config)?, original);
        }
        match id {
            1 => session.send(Request::LoginCancel).await?,
            2 => {
                session.identity.send_modify(|u| {
                    u.epoch += 1;
                    u.key = "other".into()
                });
                assert_eq!(receive(&mut session.stream).await?.epoch, 2);
                session.send(Request::SaveLogin(id)).await?;
            }
            _ => assert!(
                matches!(session.request(Request::SaveLogin(id)).await?,Event::Relogin{id:i,status:ReloginStatus::Saved{changed}} if i==id && changed==(id==3))
            ),
        }
    }
    let saved = store.load()?;
    assert_eq!(saved.account, "alice");
    assert_eq!(
        saved.custom_upload_part_size,
        previous.custom_upload_part_size
    );
    Ok(())
}

#[tokio::test]
async fn account_monitor_suspends_previous_identity_and_rejects_mismatched_credentials()
-> Result<()> {
    let server = MockServer::start();
    let _origin = identity_server(&server);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config");
    let queue = Queue::open(&dir.path().join("db"), Guard::new(vec![])?)?;
    let store = ConfigStore::new(&path);
    let mut user = config(&server)?;
    store.overwrite(&user)?;
    let (tx, mut rx) = watch::channel(account::initial());
    let mut workers = JoinSet::new();
    workers.spawn(account::monitor(path, queue.clone(), tx));
    let ready = timeout(
        Duration::from_secs(5),
        rx.wait_for(|u| u.status == Account::Ready),
    )
    .await??
    .clone();
    assert!(ready.cloud.is_some() && !ready.key.is_empty());
    user.account = "other".into();
    store.overwrite(&user)?;
    let expired = timeout(
        Duration::from_secs(5),
        rx.wait_for(|u| u.status == Account::Expired),
    )
    .await??
    .clone();
    assert!(expired.epoch > ready.epoch && expired.cloud.is_none() && expired.key.is_empty());
    assert!(!queue.accepting(&ready.key));
    user.storage_type = "unsupported".into();
    store.overwrite(&user)?;
    timeout(
        Duration::from_secs(5),
        rx.wait_for(|u| matches!(&u.status,Account::Invalid(m) if m.contains("修复"))),
    )
    .await??;
    workers.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn failed_refresh_keeps_original_config_and_does_not_activate_queue() -> Result<()> {
    let server = MockServer::start();
    let _origin = LocalOrigin::new(&server);
    let refresh = server.mock(|when, then| {
        when.path("/tellin/authTokenRefresh.do");
        then.body("<root><return>1</return></root>");
    });
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config");
    let mut expired = config(&server)?;
    expired.token_expire_time = Some(1);
    expired.save_to(&path)?;
    let original = std::fs::read(&path)?;
    let queue = Queue::open(&dir.path().join("db"), Guard::new(vec![])?)?;
    let (tx, mut rx) = watch::channel(account::initial());
    let mut workers = JoinSet::new();
    workers.spawn(account::monitor(path.clone(), queue, tx));
    let user = timeout(Duration::from_secs(5), rx.wait_for(|u| u.epoch != 0))
        .await??
        .clone();
    assert_eq!(user.status, Account::Expired);
    assert!(user.cloud.is_none());
    refresh.assert_calls(1);
    assert_eq!(std::fs::read(path)?, original);
    workers.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn qr_login_progress_requires_explicit_save_before_creating_config() -> Result<()> {
    let server = MockServer::start();
    let _origin = identity_server(&server);
    // 与库扫码测试相同的虚构登录响应和测试公钥。
    const PUBLIC_KEY: &str = "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQC1wXuue7rq+f4tdtkpjjgtihrAeR9ivCAj7WvGaJC/KRuXicBHmZ9hvfoicyfHkIHpSCjXG3MGCBvM73WVR0//J1hNoMXr2QLxvnDmIk9AC7N37SsLdqW9Oc5/xT0lceSM/N2bm9YynCjtJZYJiFIPX5mCQlPoGOwN5GXClEnY6wIDAQAB";
    const DATA: &str = "3e50db44c18af6c599f4f6f83def5f40b33ea15a92f844a835425147ab572cacac62c78e1e6ea4d83abb9885ea61bc7727b5b3d1f9dd07b8d6458390de78bf13";
    server.mock(|when, then| {
        when.path("/orchestration/auth-rebuild/key/v1.0/getRsaPublicKey");
        then.json_body(json!({"code":"0000","data":{"publicKey":PUBLIC_KEY}}));
    });
    server.mock(|when, then| {
        when.path("/user/thirdlogin");
        let scanned = std::sync::atomic::AtomicBool::new(false);
        then.respond_with(move |_| {
            let body = if scanned.swap(true, std::sync::atomic::Ordering::SeqCst) {
                json!({"code":"0000","data":DATA})
            } else {
                json!({"code":"200059548","success":false})
            };
            httpmock::HttpMockResponse::builder()
                .status(200)
                .body(body.to_string())
                .build()
        });
    });
    let mut s = Session::open(&server).await?;
    s.identity.send_modify(|u| {
        u.epoch += 1;
        u.status = Account::Missing;
        u.cloud = None;
        u.key.clear()
    });
    assert_eq!(receive(&mut s.stream).await?.epoch, 2);
    assert!(matches!(
        s.request(Request::Login { id: 9, token: None }).await?,
        Event::Relogin {
            id: 9,
            status: ReloginStatus::Qr(_)
        }
    ));
    for expected in ["scanned", "verifying", "verified"] {
        let actual = match receive(&mut s.stream).await?.event {
            Event::Relogin {
                id: 9,
                status: ReloginStatus::Scanned,
            } => "scanned",
            Event::Relogin {
                id: 9,
                status: ReloginStatus::Verifying,
            } => "verifying",
            Event::Relogin {
                id: 9,
                status: ReloginStatus::Verified,
            } => "verified",
            _ => panic!("扫码状态异常"),
        };
        assert_eq!(actual, expected);
        assert!(!s.backend.config.exists());
    }
    assert!(matches!(
        s.request(Request::SaveLogin(9)).await?,
        Event::Relogin {
            id: 9,
            status: ReloginStatus::Saved { changed: true }
        }
    ));
    assert_eq!(
        ConfigStore::new(&s.backend.config).load()?.account,
        "13800138000"
    );
    Ok(())
}

#[tokio::test]
async fn session_maps_quota_and_search_results_to_client_units_and_view_ids() -> Result<()> {
    let server = MockServer::start();
    let _origin = identity_server(&server);
    let quota = server.mock(|when, then| {
        when.path("/user/disk/quota/detail");
        then.json_body(
            json!({"success":true,"data":{"diskSize":10,"freeDiskSize":4,"quotaList":[]}}),
        );
    });
    server.mock(|when,then|{
        when.path("/search/SearchFile");
        let rows=json!([{"type":"1","name":"file","namePath":"/","size":3}]);
        then.json_body(json!({"success":true,"code":"0","resultCode":0,"count":1,"total":1,"data":null,"rows":rows}));
    });
    let mut s = Session::open(&server).await?;
    assert!(
        matches!(s.request(Request::Quota).await?,Event::Quota{used,total} if used==6*1024*1024 && total==10*1024*1024)
    );
    assert!(matches!(
        s.request(Request::Quota).await?,
        Event::Quota { .. }
    ));
    quota.assert_calls(1);
    s.backend.queue.store.write(|tx| {
        tx.execute(
            "INSERT INTO changes(account,files,trash) VALUES('alice',1,0)",
            [],
        )?;
        Ok(())
    })?;
    assert!(matches!(
        s.request(Request::Quota).await?,
        Event::Quota { .. }
    ));
    quota.assert_calls(2);
    let query = View::Search {
        path: "/".into(),
        keyword: "file".into(),
    };
    assert!(
        matches!(s.browse(42,query,1).await?,Event::Page{items,more:false,total:Some(1),..} if items[0].id=="search:42:1:0" && items[0].path=="/file" && items[0].size==Some(3))
    );
    Ok(())
}
