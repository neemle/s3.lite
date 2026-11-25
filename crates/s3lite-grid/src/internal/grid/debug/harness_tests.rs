//! The HTTP test server of the grid tests and its helper that stops a test: what a route answers is written to the wire as far as HTTP can carry it.
use super::grid_request::must;
use super::{get_hosts, start_http_server, MuxRouter};
use crate::internal::grid::manager::{HttpHandlerFunc, HttpResponse};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn the_helper_gives_the_value_of_a_step_that_worked_and_stops_with_the_reason_of_one_that_failed() {
    assert_eq!(must(Ok::<u8, &str>(3), "a step"), 3);
    let stopped = std::panic::catch_unwind(|| must(Err::<u8, &str>("it broke"), "a step")).unwrap_err();
    assert_eq!(stopped.downcast_ref::<String>().map(String::as_str), Some("a step: it broke"));
}

fn answering(status: u16, header: &[(&str, &str)]) -> HttpHandlerFunc {
    let header: Vec<(String, String)> = header.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    Arc::new(move |_request| {
        let header = header.clone();
        Box::pin(async move { HttpResponse { status, header } })
    })
}

async fn get(address: &str, path: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut answer = vec![];
    stream.read_to_end(&mut answer).await.unwrap();
    String::from_utf8_lossy(&answer).to_ascii_lowercase()
}

#[tokio::test]
async fn a_route_answer_reaches_the_wire_without_the_headers_http_cannot_carry() {
    let (hosts, mut listeners) = get_hosts(1);
    let router = MuxRouter::new();
    router.handle("/plain", answering(200, &[("X-Good", "1"), ("bad name", "2"), ("X-Bad", "a\nb")]));
    router.handle("/no-such-status", answering(42, &[]));
    let server = start_http_server(listeners.remove(0), &router);
    let address = hosts[0].trim_start_matches("http://").to_string();

    let plain = get(&address, "/plain").await;
    assert!(plain.starts_with("http/1.1 200"), "{plain}");
    assert!(plain.contains("x-good: 1"), "{plain}");
    assert!(!plain.contains("x-bad") && !plain.contains("bad name"), "a header HTTP cannot carry is left out: {plain}");
    // a status number HTTP does not have is a server error, and a path nobody serves is not found
    assert!(get(&address, "/no-such-status").await.starts_with("http/1.1 500"));
    assert!(get(&address, "/nobody").await.starts_with("http/1.1 404"));
    server.close();
}
