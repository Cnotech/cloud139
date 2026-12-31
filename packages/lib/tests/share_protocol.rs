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
    s.mock(|w,t|{
        w.path("/user/route/qryRoutePolicy");
        t.json_body(json!({"success":true,"code":"0","message":"","data":{"routePolicyList":[{"modName":"shared","httpsUrl":s.url("/yun-share")}]}}));
    });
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
    assert_eq!(detail.no_code, None);
}
#[tokio::test]
async fn detail_keeps_codes_only_when_required_or_unknown() {
    let s = MockServer::start();
    let cases = [
        ("direct", json!("1"), true, Some(true), None),
        ("required", json!(false), true, Some(false), Some("0abC")),
        ("unknown", json!(2), true, None, Some("0abC")),
        ("directEmpty", json!(true), false, Some(true), None),
        ("requiredEmpty", json!("0"), false, Some(false), None),
        ("unknownEmpty", Value::Null, false, None, None),
    ];
    let mut rows = vec![];
    for (id, flag, has_code, _, _) in &cases {
        let mut r = row(id);
        r["passwdAutoFill"] = flag.clone();
        if !has_code {
            r.as_object_mut().unwrap().remove("passwd");
        }
        rows.push(r);
    }
    s.mock(|w, t| {
        w.path(LIST);
        t.json_body(page(rows, cases.len()));
    });
    let c = client(&s);
    for (id, _, _, no_code, code) in cases {
        let detail = c
            .personal()
            .share_detail(&ShareId::parse(id).unwrap())
            .await
            .unwrap();
        assert_eq!(detail.no_code, no_code);
        assert_eq!(detail.code.as_deref(), code);
    }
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
        s.mock(|w,t|{
        w.path(READ).body_includes(format!("\"bNum\":{start},"));
        t.json_body(ok(json!({"lkName":"test","coLength":items.len().to_string(),"coLst":items,"caLength":"0","nodNum":999})));
    });
    }
    let c = client(&s);
    let link = ShareLink::parse("https://caiyun.139.com/w/i/demo", None).unwrap();
    let entries = c
        .personal()
        .scan_shared_directory(&link, "/", 201)
        .await
        .unwrap();
    assert_eq!(entries.len(), 201);
    assert_eq!(entries[200].path, "/f201");
    assert!(
        c.personal()
            .scan_shared_directory(&link, "/", 200)
            .await
            .is_err()
    );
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
    check_creation(false, None, false).await;
    check_creation(true, None, true).await;
    check_creation(false, Some(1), true).await;
    check_creation(true, Some(0), false).await;
}

async fn check_creation(requested: bool, returned: Option<u8>, effective: bool) {
    let s = MockServer::start();
    routes(&s);
    s.mock(|w,t|{
        w.path("/file/list");
        t.json_body(ok(json!({"items":[{"fileId":"11","parentFileId":"/","name":"a","type":"folder","systemDir":false},
            {"fileId":"22","parentFileId":"/","name":"b","type":"file"},
            {"fileId":"33","parentFileId":"/","name":"手机图片","type":"folder","systemDir":false}],"totalCount":3})));
    });
    s.mock(|w, t| {
        w.path("/user/status/query");
        t.json_body(ok(json!({"userDomainId":"domain"})));
    });
    let mut receipt = json!({"linkID":"Demo","linkUrl":"https://caiyun.139.com/w/i/Demo","passwd":"0abC","fileCount":1});
    if let Some(flag) = returned {
        receipt["passwdAutoFill"] = json!(flag);
    }
    let create = s.mock(|w, t| {
        w.path(CREATE)
            .header("x-yun-userdomainid", "enabled")
            .json_body_includes(
                json!({"getOutLinkReq":{
                    "caIDLst":{"item":["11"]}, "coIDLst":{"item":["22"]},
                    "encrypt":1, "passwdAutoFill":u8::from(requested)
                }})
                .to_string(),
            );
        t.json_body(ok(json!({"getOutLinkResSet":[receipt]})));
    });
    s.mock(|w,t|{
        w.path(READ).body_includes("\"passwd\":\"0abC\"");
        t.json_body(ok(json!({"lkName":"a","caLength":"1","coLength":"1","caLst":[{"caID":"11","caName":"a"}],"coLst":[{"coID":"22","coName":"b"}]})));
    });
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
        .create_share(
            &["/a".into(), "/b".into()],
            ShareOptions {
                no_code: requested,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(r.item_count, 2);
    assert_eq!(r.no_code, effective);
    assert_eq!(r.code.as_deref(), (!effective).then_some("0abC"));
    create.assert_calls(1);
}

const CANCEL: &str = "/orchestration/personalCloud-rebuild/outlink/v1.0/delOutLink";

#[tokio::test]
async fn partial_cancel_waits_for_individual_visibility_without_resending() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let s = MockServer::start();
    let read = AtomicUsize::new(0);
    let list = s.mock(|w, t| {
        w.path(LIST);
        t.respond_with(move |_| {
            let rows = if read.fetch_add(1, Ordering::SeqCst) < 2 {
                vec![row("a"), row("b")]
            } else {
                vec![row("b")]
            };
            let n = rows.len();
            httpmock::HttpMockResponse::builder()
                .status(200)
                .body(page(rows, n).to_string())
                .build()
        });
    });
    let cancel=s.mock(|w,t|{
 w.path(CANCEL);
 t.json_body(ok(json!({"result":{"resultCode":"0"},"items":[{"linkID":"a","success":true},{"linkID":"b","success":false}]})));
 });
    let c = client(&s);
    let result = c
        .personal()
        .cancel_shares(&[ShareId::parse("b").unwrap(), ShareId::parse("a").unwrap()])
        .await
        .unwrap();
    assert_eq!(result.items[0].status, CancelStatus::Failed);
    assert_eq!(result.items[1].status, CancelStatus::Cancelled);
    list.assert_calls(3);
    cancel.assert_calls(1);
}

#[tokio::test]
async fn lost_cancel_receipt_needs_revocation_evidence() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let s = MockServer::start();
    let before = AtomicBool::new(true);
    s.mock(|w, t| {
        w.path(LIST);
        t.respond_with(move |_| {
            let data = if before.swap(false, Ordering::SeqCst) {
                page(vec![row("a")], 1)
            } else {
                page(vec![], 0)
            };
            httpmock::HttpMockResponse::builder()
                .status(200)
                .body(data.to_string())
                .build()
        });
    });
    let cancel = s.mock(|w, t| {
        w.path(CANCEL);
        t.status(502);
    });
    let general = s.mock(|w, t| {
        w.path(GENERAL);
        t.json_body(json!({"success":true,"code":"200000727","resultCode":"200000727"}));
    });
    routes(&s);
    let r = client(&s)
        .personal()
        .cancel_shares(&[ShareId::parse("a").unwrap()])
        .await
        .unwrap();
    assert_eq!(r.items[0].status, CancelStatus::Cancelled);
    cancel.assert_calls(1);
    general.assert_calls(1);
}

#[tokio::test]
async fn rejects_redirect_even_with_success_envelope() {
    let s = MockServer::start();
    let next = s.mock(|w, t| {
        w.path("/other");
        t.status(200);
    });
    s.mock(|w, t| {
        w.path(LIST);
        t.status(302)
            .header("location", s.url("/other"))
            .json_body(page(vec![], 0));
    });
    assert!(
        client(&s)
            .personal()
            .list_shares(SharePage::default())
            .await
            .is_err()
    );
    next.assert_calls(0);
}
#[tokio::test]
async fn unknown_codes_are_not_credentials_and_expired_links_stop_before_info() {
    for (code, message, reason) in [
        ("02080304", "", ShareError::Expired),
        ("200000727", "", ShareError::Cancelled),
        ("999999", "无权访问该分享", ShareError::AccessDenied),
        ("999999", "请完成安全验证", ShareError::VerificationRequired),
        ("999999", "sentinel-secret", ShareError::RemoteError),
    ] {
        let s = MockServer::start();
        s.mock(|w, t| {
            w.path(GENERAL);
            t.json_body(json!({"success":true,"code":code,"resultCode":code,"message":message}));
        });
        routes(&s);
        let read = s.mock(|w, t| {
            w.path(READ);
            t.status(500);
        });
        let link = ShareLink::parse("https://caiyun.139.com/w/i/Demo", None).unwrap();
        let e = client(&s)
            .personal()
            .open_share(&link, "/", SharePage::default())
            .await
            .unwrap_err();
        assert_eq!(ShareError::from_error(&e), Some(reason));
        assert_eq!(e.api_code(), Some(code));
        assert!(!format!("{e:?} {e}").contains("sentinel-secret"));
        read.assert_calls(0);
    }
}

#[tokio::test]
async fn creation_never_delivers_a_mismatched_or_ambiguous_receipt() {
    for n in [1, 2] {
        let s = MockServer::start();
        routes(&s);
        s.mock(|w, t| {
            w.path("/file/list");
            t.json_body(ok(json!({"items":[
                {"fileId":"source","parentFileId":"/","name":"demo","type":"file"}
            ],"totalCount":1})));
        });
        s.mock(|w, t| {
            w.path("/user/status/query");
            t.json_body(ok(json!({"userDomainId":"domain"})));
        });
        let create = s.mock(|w,t| {
            w.path(CREATE);
            let receipt = json!({"linkID":"Demo","linkUrl":"https://caiyun.139.com/w/i/Demo","passwd":"0abC","fileCount":1});
            t.json_body(ok(json!({"getOutLinkResSet":vec![receipt;n]})));
        });
        let read = s.mock(|w, t| {
            w.path(READ);
            t.json_body(ok(json!({"lkName":"demo","caLength":"0","coLength":"1",
                "coLst":[{"coID":"different","coName":"demo"}]})));
        });
        let result = client(&s)
            .personal()
            .create_share(&["/demo".into()], ShareOptions::default())
            .await;
        let err = result.expect_err("范围未确认时不应交付链接");
        assert_eq!(ShareError::from_error(&err), Some(ShareError::Unconfirmed));
        assert!(!format!("{err:?}").contains("0abC"));
        create.assert_calls(1);
        read.assert_calls(if n == 1 { 3 } else { 0 });
    }
}

#[tokio::test]
async fn path_resolution_rejects_cross_window_ambiguity_and_repeated_ids() {
    for repeated in [false, true] {
        let s = MockServer::start();
        routes(&s);
        let mut rows: Vec<_> = (1..=200)
            .map(|n| json!({"caID":n.to_string(),"caName":format!("目录 {n}")}))
            .collect();
        rows[0]["caName"] = json!("中文 目录");
        s.mock(|w, t| {
            w.path(READ).body_includes("\"bNum\":1,");
            t.json_body(ok(
                json!({"lkName":"demo","caLength":"200","coLength":"0","caLst":rows}),
            ));
        });
        let second = s.mock(|w, t| {
            w.path(READ).body_includes("\"bNum\":201,");
            let id = if repeated { "1" } else { "201" };
            t.json_body(ok(json!({"lkName":"demo","caLength":"1","coLength":"0",
                "caLst":[{"caID":id,"caName":"中文 目录"}]})));
        });
        let link = ShareLink::parse("https://caiyun.139.com/w/i/Demo", None).unwrap();
        let err = client(&s)
            .personal()
            .open_share(&link, "/中文 目录", SharePage::default())
            .await
            .unwrap_err();
        let expected = if repeated {
            ShareError::ProtocolError
        } else {
            ShareError::PathAmbiguous
        };
        assert_eq!(ShareError::from_error(&err), Some(expected));
        second.assert_calls(1);
    }
}

#[tokio::test]
async fn fixed_directory_rules_use_real_parent_and_system_flag() {
    let s = MockServer::start();
    for parent in ["/", "ordinary"] {
        let mut items = vec![];
        for (n, name) in ["手机图片", "AI空间", "我的应用收藏", "同步盘"]
            .iter()
            .enumerate()
        {
            items.push(json!({
                "fileId":format!("dir{n}"), "parentFileId":parent, "name":name,
                "type":"folder", "systemDir":parent == "/" && n==2
            }));
        }
        if parent == "/" {
            items.push(json!({"fileId":"ordinary","name":"普通","parentFileId":"/","type":"folder","systemDir":false}));
        }
        s.mock(|w, t| {
            w.path("/file/list")
                .body_includes(format!("\"parentFileId\":\"{parent}\""));
            t.json_body(ok(json!({"items":items,"totalCount":items.len()})));
        });
    }
    let write = s.mock(|w, t| {
        w.path(CREATE);
        t.status(500);
    });
    let c = client(&s);
    let d = c.personal();
    d.check_share_sources(&["/同步盘".into(), "/普通".into()])
        .await
        .unwrap();
    for name in ["手机图片", "AI空间", "我的应用收藏"] {
        let path = format!("/{name}");
        let rejected = d
            .create_share(
                &["/同步盘".into(), path.as_str().into()],
                ShareOptions::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(
            ShareError::from_error(&rejected),
            Some(ShareError::SelectionInvalid)
        );
        assert!(rejected.to_string().contains(name));
    }
    d.check_share_sources(&[
        "/普通/手机图片".into(),
        "/普通/AI空间".into(),
        "/普通/我的应用收藏".into(),
    ])
    .await
    .unwrap();
    write.assert_calls(0);
}

#[tokio::test]
async fn shared_file_download_and_save_use_the_resource_path_without_subscribing() {
    let s = MockServer::start();
    s.mock(|w,t|{w.path("/user/route/qryRoutePolicy");t.json_body(json!({"success":true,"code":"0","message":"","data":{"routePolicyList":[{"modName":"shared","httpsUrl":s.url("/yun-share")}]}}));});
    let mut general = s.mock(|w, t| {
        w.path(GENERAL);
        t.json_body(ok(
            json!({"getOutLinkGeneralResp":{"outLinkGeneral":[{"ownerUserId":"owner"}]}}),
        ));
    });
    s.mock(|w,t|{w.path(READ);t.json_body(ok(json!({"lkName":"demo","caLength":0,"coLength":1,"coLst":[{"coID":"file1","coName":"a.txt","path":"private/resource","coSize":3}]})));});
    let dl=s.mock(|w,t|{w.path("/yun-share/richlifeApp/devapp/IOutLink/dlFromOutLinkV3").json_body(json!({"dlFromOutLinkReqV3":{"account":"tester","linkID":"sample","coIDLst":{"item":["private/resource"]}}}));t.json_body(ok(json!({"redrUrl":s.url("/file")})));});
    let get = s.mock(|w, t| {
        w.method(GET).path("/file").header_missing("authorization");
        t.body("abc");
    });
    let save = s.mock(|w, t| {
        w.path("/yun-share/richlifeApp/devapp/IBatchOprTask/createOuterLinkBatchOprTask")
            .body_includes("\"contentInfoList\":[\"private/resource\"]")
            .body_includes("\"newCatalogID\":\"target\"");
        t.json_body(ok(json!({"taskID":"job"})));
    });
    s.mock(|w,t|{w.path("/yun-share/richlifeApp/devapp/IBatchOprTask/queryBatchOprTaskDetail");t.json_body(ok(json!({"batchOprTask":{"taskID":"job","taskStatus":2},"contentList":{"idRspInfo":[{"reason":"0000","rstId":"copy"}]}})));});
    let subscribe = s.mock(|w, t| {
        w.path_includes("/subscribe/");
        t.status(403);
    });
    let c = client(&s);
    let d = c.personal();
    let link = ShareLink::parse("https://caiyun.139.com/w/i/sample", Some("ab12")).unwrap();
    let list = d
        .open_share(&link, "/", SharePage::new(1, 100).unwrap())
        .await
        .unwrap();
    let e = &list.items[0];
    assert!(!format!("{e:?}").contains("private/resource"));
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("a.txt");
    d.download_shared_file(e, &dest, Default::default())
        .await
        .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"abc");
    dl.assert_calls(1);
    get.assert_calls(1);
    let target = cloud139::Entry::new("target", "目录", cloud139::EntryKind::Folder);
    let task = d.save_shared_entry(&link, e, &target).await.unwrap();
    assert_eq!(
        d.share_save_status(&task).await.unwrap(),
        SaveStatus::Saved("copy".into())
    );
    general.delete();
    s.mock(|w, t| {
        w.path(GENERAL);
        t.json_body(ok(json!({})));
    });
    let managed = c.with_managed_execution(|event| {
        assert!(
            !matches!(event, cloud139::execution::Event::Intent(_)),
            "缺少分享者信息时不能记录写入意图"
        );
        Ok(())
    });
    assert!(
        managed
            .personal()
            .save_shared_entry(&link, e, &target)
            .await
            .is_err()
    );
    save.assert_calls(1);
    subscribe.assert_calls(0);
}

#[tokio::test]
async fn shared_download_refreshes_expired_url_once_and_checks_digest_before_publish() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let s = MockServer::start();
    routes(&s);
    s.mock(|w,t| {
        w.path(READ);
        t.json_body(ok(json!({"lkName":"demo","caLength":0,"coLength":1,"coLst":[
            {"coID":"file","coName":"a.txt","path":"resource","coSize":3,"contentHashAlgorithm":"SHA-256",
             "contentHash":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}
        ]})));
    });
    let urls = [s.url("/expired"), s.url("/fresh"), s.url("/bad")];
    let calls = AtomicUsize::new(0);
    let request = s.mock(|w, t| {
        w.path_includes("/dlFromOutLinkV3");
        t.respond_with(move |_| {
            let index = calls.fetch_add(1, Ordering::SeqCst);
            httpmock::HttpMockResponse::builder()
                .status(200)
                .body(ok(json!({"redrUrl":urls[index]})).to_string())
                .build()
        });
    });
    s.mock(|w, t| {
        w.path("/expired");
        t.status(403);
    });
    s.mock(|w, t| {
        w.path("/fresh");
        t.body("abc");
    });
    s.mock(|w, t| {
        w.path("/bad");
        t.body("xyz");
    });
    let cloud = client(&s);
    let drive = cloud.personal();
    let link = ShareLink::parse("https://caiyun.139.com/w/i/sample", None).unwrap();
    let listing = drive
        .open_share(&link, "/", SharePage::default())
        .await
        .unwrap();
    let entry = &listing.items[0];
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.txt");
    drive
        .download_shared_file(entry, &path, Default::default())
        .await
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"abc");
    let bad = root.path().join("bad");
    assert!(
        drive
            .download_shared_file(entry, &bad, Default::default())
            .await
            .is_err()
    );
    assert!(!bad.exists());
    request.assert_calls(3);
}
