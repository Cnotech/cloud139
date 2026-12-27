use cloud139::{ClientError, Cloud139, Config, ConflictPolicy};
use httpmock::prelude::*;
use serde_json::json;
use sha2::{Digest, Sha256};

fn client(server: &MockServer) -> Cloud139 {
    server.mock(|when, then| {
        when.path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    let mut cfg = Config::default();
    cfg.personal_cloud_host = Some(server.base_url());
    cfg.custom_upload_part_size = 2;
    Cloud139::new(cfg).unwrap()
}

#[tokio::test]
async fn sequential_parts_must_match_the_declared_size_and_hash() {
    let hash = hex::encode(Sha256::digest(b"abc"));
    for data in ["abc", "ab", "abcd", "abz"] {
        let server = MockServer::start();
        let account = client(&server);
        let cloud = account.personal();
        let created = server.mock(|when, then| {
            when.method(POST).path("/file/create").json_body_includes(
                json!({"name":"x.bin","size":3,"parentFileId":"/","contentHash":hash}).to_string(),
            );
            then.json_body(
                json!({"success":true,"data":{"fileId":"new","uploadId":"upload","partInfos":[
                    {"partNumber":1,"uploadUrl":server.url("/first")},
                    {"partNumber":2,"uploadUrl":server.url("/last")}
                ]}}),
            );
        });
        let first = server.mock(|when, then| {
            when.method(PUT).path("/first").body("ab");
            then.status(200);
        });
        let last = server.mock(|when, then| {
            when.method(PUT).path("/last").body("c");
            then.status(200);
        });
        let complete = server.mock(|when, then| {
            when.path("/file/complete");
            then.json_body(json!({"success":true}));
        });
        let result = cloud
            .upload_stream(
                "/x.bin",
                data.as_bytes(),
                3,
                &hash.to_uppercase(),
                Default::default(),
            )
            .await;
        assert_eq!(result.is_ok(), data == "abc", "{result:?}");
        created.assert_calls(1);
        first.assert_calls(1);
        last.assert_calls(usize::from(data == "abc"));
        complete.assert_calls(usize::from(data == "abc"));
    }
}

#[tokio::test]
async fn empty_stream_uploads_one_zero_length_part_when_requested() {
    let server = MockServer::start();
    let account = client(&server);
    let hash = hex::encode(Sha256::digest([]));
    let created = server.mock(|when, then| {
        when.method(POST).path("/file/create").json_body_includes(
            json!({
                "size":0,"contentHash":hash,
                "partInfos":[{"partNumber":1,"partSize":0,"parallelHashCtx":{"partOffset":0}}]
            })
            .to_string(),
        );
        then.json_body(json!({"success":true,"data":{
            "fileId":"new","uploadId":"upload",
            "partInfos":[{"partNumber":1,"uploadUrl":server.url("/part")}]
        }}));
    });
    let part = server.mock(|when, then| {
        when.method(PUT)
            .path("/part")
            .header("Content-Length", "0")
            .body("");
        then.status(200);
    });
    let complete = server.mock(|when, then| {
        when.method(POST).path("/file/complete").json_body_includes(
            json!({"fileId":"new","uploadId":"upload","contentHash":hash}).to_string(),
        );
        then.json_body(json!({"success":true,"data":{"name":"actual.bin","fileId":"new","parentFileId":"/","type":"file"}}));
    });
    let receipt = account
        .personal()
        .upload_stream(
            "/empty.bin",
            tokio::io::empty(),
            0,
            &hash,
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(receipt.path.as_deref(), Some("/actual.bin"));
    created.assert_calls(1);
    part.assert_calls(1);
    complete.assert_calls(1);
}

#[tokio::test]
async fn rapid_upload_needs_no_input_and_creation_is_never_retried() {
    for success in [false, true] {
        let server = MockServer::start();
        let account = client(&server);
        let cloud = account.personal();
        let created=server.mock(|when,then|{
            when.path("/file/create");
            then.json_body(json!({"success":success,"code":"04000015","data":{"fileId":"new","rapidUpload":true}}));
        });
        let hash = hex::encode(Sha256::digest(b"abc"));
        let result = cloud
            .upload_stream("/x", tokio::io::empty(), 3, &hash, Default::default())
            .await;
        if success {
            let receipt = result.unwrap();
            assert_eq!(receipt.id, "new");
            assert_eq!(receipt.path, None);
        } else {
            let err = result.unwrap_err();
            assert_eq!(err.api_code(), Some("04000015"));
            assert!(!err.is_transient());
        }
        created.assert_calls(1);
    }
}

#[tokio::test]
async fn stream_conflict_policy_only_allows_same_name_files() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"old","name":"x","type":"file"},
            {"fileId":"dir","name":"docs","type":"folder"}
        ]}}));
    });
    let create = server.mock(|when, then| {
        when.method(POST).path("/file/create");
        then.json_body(
            json!({"success":true,"data":{"fileId":"new","fileName":"x (1)","rapidUpload":true}}),
        );
    });
    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    let account = Cloud139::new(config).unwrap();
    let cloud = account.personal();
    let hash = hex::encode(Sha256::digest(b"abc"));
    let upload = |path, policy| cloud.upload_stream(path, &b"abc"[..], 3, &hash, policy);

    assert!(matches!(
        upload("/x", ConflictPolicy::default()).await,
        Err(err) if err.kind()==cloud139::ClientErrorKind::FileConflict
    ));
    assert!(matches!(
        upload("/docs", ConflictPolicy::AllowFileConflict).await,
        Err(ClientError {
            detail: cloud139::ClientErrorDetail::DirectoryConflict { .. },
            ..
        })
    ));
    create.assert_calls(0);
    let uploaded = upload("/x", ConflictPolicy::AllowFileConflict)
        .await
        .unwrap();
    assert_eq!(uploaded.id, "new");
    assert_eq!(uploaded.path.as_deref(), Some("/x (1)"));
    create.assert_calls(1);
}

#[tokio::test]
async fn malformed_stream_requests_fail_before_contacting_cloud() {
    let server = MockServer::start();
    let mut cfg = Config::default();
    cfg.personal_cloud_host = Some(server.base_url());
    let account = Cloud139::new(cfg).unwrap();
    let cloud = account.personal();
    let requests = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let hash = hex::encode(Sha256::digest([]));
    for (path, size, sha) in [
        ("/x", 0, hash.as_str()),
        ("/x", 1, "bad"),
        ("/dir/", 1, &hash),
        ("/x", u64::MAX, &hash),
    ] {
        assert!(
            cloud
                .upload_stream(path, "x".as_bytes(), size, sha, Default::default())
                .await
                .is_err()
        );
    }
    requests.assert_calls(0);
}

#[tokio::test]
async fn missing_upload_evidence_never_authorizes_a_retry() {
    let server = MockServer::start();
    let create = server.mock(|when, then| {
        when.path("/file/create");
        then.json_body(json!({"success":true,"data":{"rapidUpload":true}}));
    });
    let hash = hex::encode(Sha256::digest(b"abc"));
    let error = client(&server)
        .personal()
        .upload_stream("/x", tokio::io::empty(), 3, &hash, Default::default())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), cloud139::ClientErrorKind::OutcomeUnknown);
    assert!(error.outcome_unknown());
    create.assert_calls(1);
}
