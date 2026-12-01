use super::{connect, post};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};

#[test]
fn the_webhook_probe_reports_an_endpoint_that_refuses_the_connection() {
    let address: SocketAddr = "127.0.0.1:1".parse().unwrap();

    let failure = connect(address).unwrap_err();

    assert!(crate::pkg::net::is_conn_refused_err(&failure), "unexpected probe failure: {failure}");
}

// The endpoint answers once with a 202, which is what the target treats as delivered; the real reqwest transport of
// the target must read that status and drain the body.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_webhook_post_returns_the_status_of_the_endpoint() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = socket.read(&mut request);
        socket.write_all(b"HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\n\r\n").unwrap();
        let _ = socket.flush();
    });

    let status = post(reqwest::Client::new()
        .post(format!("http://{address}/notifications"))
        .json(&serde_json::json!({ "event": "s3:ObjectCreated:Put" })))
        .unwrap();
    server.join().unwrap();

    assert_eq!(status, reqwest::StatusCode::ACCEPTED);
}