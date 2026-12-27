use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::services::search::{SearchOptions, SearchPage, search};
use crate::{ClientError, EntryKind};
use httpmock::{Mock, prelude::*};
use serde_json::{Value, json};

fn routes(server: &MockServer) -> Mock<'_> {
    server.mock(|when, then| {
        when.method(POST)
            .path("/route")
            .header("Authorization", "Basic test")
            .json_body_includes(json!({"userInfo":{"accountName":"owner"}}).to_string());
        then.json_body(
            json!({"success":true,"code":"0","message":"","data":{"routePolicyList":[
                {"modName":"personal","httpsUrl":server.url("/hcy")},
                {"modName":"search","httpsUrl":server.url("/search/")}
            ]}}),
        );
    })
}

async fn query<'a>(
    server: &MockServer,
    path: impl Into<crate::EntryRef<'a>>,
    options: SearchOptions,
) -> Result<SearchPage, ClientError> {
    let config = Config {
        account: "owner".into(),
        authorization: "test".into(),
        ..Config::default()
    };
    search(
        PersonalConfig::new(&config)?,
        &HttpClientWrapper::new()?,
        &server.url("/route"),
        " 合同 ",
        path.into(),
        options,
    )
    .await
}

fn listing<'a>(server: &'a MockServer, parent: &str, items: Value) -> Mock<'a> {
    server.mock(|when, then| {
        when.method(POST)
            .path("/hcy/file/list")
            .json_body_includes(json!({"parentFileId":parent}).to_string());
        then.json_body(json!({"success":true,"data":{"items":items}}));
    })
}

#[tokio::test]
async fn global_search_uses_only_search_route_and_keeps_same_names() {
    let server = MockServer::start();
    let route = routes(&server);
    let page = server.mock(|when, then| {
        when.method(POST).path("/search/SearchFile").header("Authorization", "Basic test")
            .header_exists("mcloud-sign")
            .json_body(json!({
                "conditions":{"keyword":" 合同 ","owner":"owner","type":0},
                "showInfo":{"returnTotalCountFlag":true,"sortInfos":[],"startNum":101,"stopNum":200}
            }));
        then.json_body(json!({"success":true,"code":"0","resultCode":0,"count":3,"total":103,"data":null,"rows":[
            {"type":"2","name":"合同","namePath":"/项目/合同","size":null},
            {"type":"1","name":"合同.txt","namePath":"/","size":0,"updatedAt":"20261117201940"},
            {"type":"1","name":"合同.txt","namePath":"/项目/合同","updatedAt":"unknown"}
        ]}));
    });
    let unexpected = server.mock(|when, then| {
        when.any_request();
        then.status(400);
    });
    let result = query(
        &server,
        "/",
        SearchOptions {
            page: 2,
            page_size: 100,
        },
    )
    .await
    .unwrap();
    assert_eq!(result.total, 103);
    assert_eq!(result.items[0].kind, EntryKind::Folder);
    assert_eq!(result.items[0].path, "/项目/合同");
    assert_eq!(result.items[1].path, "/合同.txt");
    assert_eq!(result.items[1].size, Some(0));
    assert_eq!(
        result.items[1].modified.unwrap().to_rfc3339(),
        "2026-11-17T12:19:40+00:00"
    );
    assert_eq!(result.items[2].path, "/项目/合同/合同.txt");
    assert_eq!(result.items[2].modified, None);
    route.assert_calls(1);
    page.assert_calls(1);
    unexpected.assert_calls(0);
}

#[tokio::test]
async fn scoped_search_resolves_only_the_requested_folder_and_checks_boundaries() {
    let server = MockServer::start();
    let route = routes(&server);
    let root = listing(
        &server,
        "/",
        json!([{"type":"folder","fileId":"p","name":"项目"}]),
    );
    let parent = listing(
        &server,
        "p",
        json!([{"type":"folder","fileId":"target","name":"甲"}]),
    );
    let details = [("target","p","甲"),("p","/","项目")].map(|(id,parent,name)| {
        server.mock(|when,then| {
            when.method(POST).path("/hcy/file/get").json_body(json!({"fileId":id}));
            then.json_body(json!({"success":true,"data":{"type":"folder","name":name,"fileId":id,"parentFileId":parent}}));
        })
    });
    for (base, allowed) in [
        ("/项目/甲/子目录", true),
        ("/项目/甲方", false),
        ("/项目/甲/../乙", false),
    ] {
        let mut page = server.mock(|when, then| {
            when.method(POST).path("/search/SearchFile").json_body(json!({
                "conditions":{"keyword":" 合同 ","owner":"owner","type":0,"fullFileIdPath":"target"},
                "showInfo":{"returnTotalCountFlag":true,"sortInfos":[],"startNum":4,"stopNum":6}
            }));
            then.json_body(json!({"success":true,"count":1,"total":4,"rows":[
                {"type":"1","name":"合同.txt","namePath":base}
            ]}));
        });
        for reference in [
            crate::EntryRef::Id("target"),
            crate::EntryRef::Path("项目//甲/"),
            crate::EntryRef::Located {
                path: "/项目/甲",
                id: "target",
            },
        ] {
            let result = query(
                &server,
                reference,
                SearchOptions {
                    page: 2,
                    page_size: 3,
                },
            )
            .await;
            assert_eq!(result.is_ok(), allowed, "{result:?}");
            if let Ok(page) = result {
                assert_eq!(page.path, "/项目/甲");
                assert_eq!(page.items[0].path, "/项目/甲/子目录/合同.txt");
            }
        }
        page.assert_calls(3);
        page.delete();
    }
    for detail in details {
        detail.assert_calls(3);
    }
    route.assert_calls(9);
    root.assert_calls(6);
    parent.assert_calls(6);
}

#[tokio::test]
async fn scoped_search_rejects_replaced_folder_before_searching() {
    let server = MockServer::start();
    let _route = routes(&server);
    let root = listing(
        &server,
        "/",
        json!([{"type":"folder","fileId":"new","name":"项目"}]),
    );
    let page = server.mock(|when, then| {
        when.path_suffix("/SearchFile");
        then.status(400);
    });
    let error = query(
        &server,
        crate::EntryRef::Located {
            path: "/项目",
            id: "old",
        },
        SearchOptions::default(),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("标识已变更"));
    root.assert_calls(1);
    page.assert_calls(0);
}

#[tokio::test]
async fn search_never_falls_back_to_root_or_uses_personal_as_search_host() {
    let server = MockServer::start();
    let mut route = routes(&server);
    let root = listing(
        &server,
        "/",
        json!([{"type":"file","fileId":"f","name":"file"}]),
    );
    let any_search = server.mock(|when, then| {
        when.path_suffix("/SearchFile");
        then.status(400);
    });
    for path in ["/missing", "/file"] {
        assert!(
            query(&server, path, SearchOptions::default())
                .await
                .is_err()
        );
    }
    root.assert_calls(2);
    route.delete();
    let no_search = server.mock(|when, then| {
        when.path("/route");
        then.json_body(
            json!({"success":true,"code":"0","message":"","data":{"routePolicyList":[
                {"modName":"personal","httpsUrl":server.url("/hcy")}
            ]}}),
        );
    });
    let err = query(&server, "/", SearchOptions::default())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("搜索服务地址"));
    no_search.assert_calls(1);
    any_search.assert_calls(0);
}

#[tokio::test]
async fn search_distinguishes_empty_results_and_failures() {
    let server = MockServer::start();
    let _route = routes(&server);
    for (body, ok) in [
        (json!({"success":true,"rows":[],"total":0,"count":0}), true),
        (json!({"success":true,"total":0,"count":0}), false),
        (json!({"success":true,"rows":[],"total":2,"count":1}), false),
        (
            json!({"success":true,"rows":[{"type":"9","name":"x","namePath":"/"}],"total":1,"count":1}),
            false,
        ),
        (
            json!({"success":true,"resultCode":7,"rows":[],"total":0,"count":0}),
            false,
        ),
        (
            json!({"success":false,"code":"04000015","message":"服务超时"}),
            false,
        ),
    ] {
        let mut page = server.mock(|when, then| {
            when.path("/search/SearchFile");
            then.json_body(body.clone());
        });
        let result = query(&server, "/", SearchOptions::default()).await;
        assert_eq!(result.is_ok(), ok, "{body}");
        if body["success"] == false {
            assert!(
                matches!(result, Err(ClientError {detail:crate::ClientErrorDetail::ApiTransient(e), ..}) if e.code.as_deref()==Some("04000015"))
            );
        }
        page.delete();
    }
}
