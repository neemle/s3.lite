//! Removing a document: the node is asked whether it exists first, and both answers can fail.
use crate::common::{clean, ev};
use s3lite_bucket_rules::internal::event::{NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, ElasticsearchArgs};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

/// Reads the head of the next request of `connection`; `None` when the client is gone.
fn next_request(connection: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if connection.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let length = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|value| value.trim().parse().ok()));
    std::io::copy(&mut Read::by_ref(connection).take(length.unwrap_or(0)), &mut std::io::sink()).ok()?;
    Some(head)
}

fn respond(connection: &mut TcpStream, status: u16, body: &str) -> bool {
    let response = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    connection.write_all(response.as_bytes()).is_ok()
}

/// A node that answers the existence check with `check`, and hangs up on the removal itself.
fn serve(mut connection: TcpStream, check: u16) {
    while let Some(head) = next_request(&mut connection) {
        let answered = match head.split(' ').next().unwrap_or_default() {
            "HEAD" if head.starts_with("HEAD /events/_doc") => respond(&mut connection, check, ""),
            "DELETE" => return,
            "GET" if head.starts_with("GET / ") => respond(&mut connection, 200, r#"{"version":{"number":"7.17.3"}}"#),
            _ => respond(&mut connection, 200, "{}"),
        };
        if !answered {
            return;
        }
    }
}

fn node(check: u16) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            std::thread::spawn(move || serve(connection, check));
        }
    });
    url
}

fn remove_with_check_answered(check: u16) -> anyhow::Error {
    let url = xnet::parse_url(&node(check)).unwrap();
    let args = ElasticsearchArgs { enable: true, format: NAMESPACE_FORMAT.to_string(), url, index: "events".to_string(), ..Default::default() };
    let target = target::new_elasticsearch_target("delete", args, Arc::new(|_ctx, _err, _id, _kind| {})).unwrap();
    let mut removal = ev("photos", "old.png");
    removal.event_name = OBJECT_REMOVED_DELETE;
    target.save(removal).unwrap_err()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_existence_check_is_reported_and_nothing_is_deleted() {
    let _e = clean();
    let error = remove_with_check_answered(500).to_string();
    assert!(error.starts_with("Unable to check Elasticsearch document before deletion (500"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removal_that_gets_no_answer_is_an_error() {
    let _e = clean();
    let error = remove_with_check_answered(200).to_string();
    assert!(!error.starts_with("Delete err"), "{error}");
}
