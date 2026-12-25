//! 独立进程内捕获请求事件，避免全局日志器影响其他用例。
use cloud139::{
    Cloud139, Config,
    execution::{SyncPhase, trace_sync},
};
use httpmock::prelude::*;
use std::{sync::Mutex, time::Duration};

struct Events(Mutex<Vec<String>>);
static EVENTS: Events = Events(Mutex::new(Vec::new()));

impl log::Log for Events {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.target() == "cloud139::debug"
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let line = record.args().to_string();
            if line.contains("event=http_request_") {
                self.0.lock().unwrap().push(line);
            }
        }
    }
    fn flush(&self) {}
}

#[tokio::test]
async fn cancelled_and_finished_requests_each_have_one_end() {
    log::set_logger(&EVENTS).unwrap();
    log::set_max_level(log::LevelFilter::Debug);
    let server = MockServer::start();
    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    let cloud = Cloud139::new(config).unwrap();
    let mut slow = server.mock(|when, then| {
        when.path("/file/list");
        then.delay(Duration::from_secs(3));
    });
    let mut pages = cloud.personal().list_pages("/").await.unwrap();
    tokio::select! {
        _=trace_sync(SyncPhase::Scan,true,pages.next_page())=>panic!("延迟请求提前结束"),
        _=async {
            while slow.calls()==0 {tokio::time::sleep(Duration::from_millis(5)).await;}
        }=>{}
    }
    slow.delete();
    let ready = server.mock(|when, then| {
        when.path("/file/list");
        then.json_body(serde_json::json!({"success":true,"data":{"items":[]}}));
    });
    cloud
        .personal()
        .list_pages("/")
        .await
        .unwrap()
        .next_page()
        .await
        .unwrap();
    ready.assert_calls(1);
    let lines = EVENTS.0.lock().unwrap();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].contains("event=http_request_start request_id=1 "));
    assert!(lines[0].contains("operation=sync phase=scan direction=upload"));
    assert!(lines[1].contains("event=http_request_end request_id=1 "));
    assert!(lines[1].contains("status=- ") && lines[1].ends_with("outcome=dropped"));
    assert!(lines[2].contains("event=http_request_start request_id=2 "));
    assert!(!lines[2].contains("operation=sync"));
    assert!(lines[3].contains("event=http_request_end request_id=2 "));
    assert!(lines[3].contains("status=200 ") && lines[3].ends_with("outcome=ok"));
}
