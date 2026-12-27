use cloud139::{Cloud139, Config, list::ListOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

#[tokio::test]
async fn client_reuses_connection_across_list_calls() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut stream = BufReader::new(socket);
        for _ in 0..2 {
            let mut line = String::new();
            stream.read_line(&mut line).unwrap();
            assert_eq!(line, "POST /file/search HTTP/1.1\r\n");
            let mut length = None;
            loop {
                line.clear();
                assert!(stream.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; length.unwrap()];
            stream.read_exact(&mut body).unwrap();
            let response =
                r#"{"success":true,"data":{"items":[],"totalCount":0,"nextPageCursor":""}}"#;
            write!(
                stream.get_mut(),
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        }
    });
    let client = Cloud139::new({
        let mut cfg = Config::default();
        cfg.personal_cloud_host = Some(host);
        cfg
    })
    .unwrap();
    assert_eq!(client.personal().list("/").await.unwrap().total, 0);
    let mut options = ListOptions::default();
    options.page_size = 2;
    assert_eq!(
        client
            .clone()
            .personal()
            .list_with_options("/", options)
            .await
            .unwrap()
            .total,
        0
    );
    server.join().unwrap();
}
