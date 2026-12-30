#![cfg(feature = "test-support")]
use cloud139::{Cloud139, Config, TestEndpoint, share::*};
use httpmock::prelude::*;
use serde_json::{Value, json};
const LIST: &str = "/orchestration/personalCloud-rebuild/outlink/v1.0/getOutLinkList";
const GENERAL: &str = "/yun-share/richlifeApp/devapp/IOutLink/getOutLinkGeneral";
const READ: &str = "/yun-share/richlifeApp/devapp/IOutLink/getOutLinkInfoV6";
const CREATE: &str = "/yun-share/richlifeApp/devapp/IOutLink/getOutLink";
fn client(s: &MockServer) -> Cloud139 {
    let mut cfg = Config::default();
    cfg.account = "tester".into();
    cfg.authorization = "fake-auth".into();
    cfg.storage_type = "personal_new".into();
    Cloud139::builder(cfg)
        .test_endpoint(TestEndpoint::loopback(&s.base_url()).unwrap())
        .build()
        .unwrap()
}
fn ok(data: Value) -> Value {
    json!({"success":true,"code":"0","resultCode":"0","data":data})
}
fn routes(s: &MockServer) {
    s.mock(|w,t|{w.path("/user/route/qryRoutePolicy");t.json_body(json!({"success":true,"code":"0","message":"","data":{"routePolicyList":[{"modName":"shared","httpsUrl":s.url("/yun-share")}]}}));});
    s.mock(|w, t| {
        w.path(GENERAL);
        t.json_body(ok(json!({"isPasswd":0})));
    });
}
fn row(id: &str) -> Value {
    json!({"linkID":id,"lkName":"demo","isOutLinkInvalid":0,"expireTime":"","url":format!("https://caiyun.139.com/w/i/{id}"),"dlTimes":0,"passwd":"0abC"})
}
fn page(rows: Vec<Value>, total: usize) -> Value {
    ok(
        json!({"result":{"resultCode":"0"},"getOutLinkLstRes":{"count":total.to_string(),"outLinks":rows}}),
    )
}
#[tokio::test]
async fn management_rechecks_overflow_and_finds_id() {
    let s = MockServer::start();
    s.mock(|w, t| {
        w.path(LIST).body_includes("\"bNum\":201");
        t.json_body(page(vec![], 0));
    });
    s.mock(|w, t| {
        w.path(LIST).body_includes("\"eNum\":1,");
        t.json_body(page(vec![row("x")], 101));
    });
    s.mock(|w, t| {
        w.path(LIST).body_includes("\"bNum\":101");
        t.json_body(page(vec![row("Z")], 101));
    });
    s.mock(|w, t| {
        w.path(LIST);
        t.json_body(page((0..100).map(|i| row(&i.to_string())).collect(), 101));
    });
    let c = client(&s);
    let drive = c.personal();
    let l = drive
        .list_shares(SharePage::new(3, 100).unwrap())
        .await
        .unwrap();
    assert_eq!(l.total, 101);
    assert!(l.items.is_empty());
    let detail = drive
        .share_detail(&ShareId::parse("Z").unwrap())
        .await
        .unwrap();
    assert_eq!(detail.code.as_deref(), Some("0abC"));
    assert_eq!(detail.summary.downloads, Some(0));
    assert_eq!(detail.auto_fill, None);
}
#[tokio::test]
async fn extraction_errors_keep_input_context() {
    let s = MockServer::start();
    routes(&s);
    s.mock(|w, t| {
        w.path(READ);
        t.json_body(json!({"success":true,"code":"9188","resultCode":"9188","desc":"secret"}));
    });
    let c = client(&s);
    let link = ShareLink::parse("https://caiyun.139.com/w/i/Demo", None).unwrap();
    for (v, kind) in [
        (&link, ShareError::CodeRequired),
        (&link.with_code("0123").unwrap(), ShareError::CodeInvalid),
    ] {
        let e = c
            .personal()
            .open_share(v, "/", SharePage::default())
            .await
            .unwrap_err();
        assert_eq!(ShareError::from_error(&e), Some(kind));
        assert!(!format!("{e:?}").contains("secret"));
    }
}
#[tokio::test]
async fn windows_are_contiguous_and_ignore_node_count() {
    let s = MockServer::start();
    routes(&s);
    for (start, end) in [(1, 200), (201, 201)] {
        let items = (start..=end)
            .map(|n| json!({"coID":n.to_string(),"coName":format!("f{n}"),"coSize":n}))
            .collect::<Vec<_>>();
        s.mock(|w,t|{w.path(READ).body_includes(format!("\"bNum\":{start},"));t.json_body(ok(json!({"lkName":"test","coLength":items.len().to_string(),"coLst":items,"caLength":"0","nodNum":999})));});
    }
    let c = client(&s);
    let link = ShareLink::parse("https://caiyun.139.com/w/i/demo", None).unwrap();
    for (p, total, n) in [(1, None, 100), (3, Some(201), 1), (4, Some(201), 0)] {
        let dir = c
            .personal()
            .open_share(&link, "/", SharePage::new(p, 100).unwrap())
            .await
            .unwrap();
        assert_eq!((dir.total, dir.items.len()), (total, n));
        if p == 3 {
            assert_eq!(dir.items[0].path, "/f201")
        }
    }
}
#[tokio::test]
async fn creation_checks_exact_identity() {
    let s = MockServer::start();
    routes(&s);
    s.mock(|w,t|{w.path("/file/list");t.json_body(ok(json!({"items":[{"fileId":"11","parentFileId":"/","name":"a","type":"folder","systemDir":false},{"fileId":"22","parentFileId":"/","name":"b","type":"file"},{"fileId":"33","parentFileId":"/","name":"手机图片","type":"folder","systemDir":false}],"totalCount":3})));});
    s.mock(|w, t| {
        w.path("/user/status/query");
        t.json_body(ok(json!({"userDomainId":"domain"})));
    });
    let create=s.mock(|w,t|{w.path(CREATE).header("x-yun-userdomainid","enabled").body_includes("\"caIDLst\":{\"item\":[\"11\"]}").body_includes("\"coIDLst\":{\"item\":[\"22\"]}");t.json_body(ok(json!({"getOutLinkResSet":[{"linkID":"Demo","linkUrl":"https://caiyun.139.com/w/i/Demo","passwd":"0abC","fileCount":1}]})));});
    s.mock(|w,t|{w.path(READ);t.json_body(ok(json!({"lkName":"a","caLength":"1","coLength":"1","caLst":[{"caID":"11","caName":"a"}],"coLst":[{"coID":"22","coName":"b"}]})));});
    let c = client(&s);
    let d = c.personal();
    for b in ["/手机图片", "/a", "/sub/c"] {
        assert!(
            d.create_share(&["/a".into(), b.into()], ShareOptions::default())
                .await
                .is_err()
        )
    }
    let r = d
        .create_share(&["/a".into(), "/b".into()], ShareOptions::default())
        .await
        .unwrap();
    assert_eq!(r.item_count, 2);
    create.assert_calls(1);
}
