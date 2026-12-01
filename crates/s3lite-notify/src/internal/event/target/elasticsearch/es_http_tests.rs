use super::{send_request, EsClientV7};
use crate::internal::event::target::elasticsearch::es_document::new_client_v7;
use crate::internal::event::target::elasticsearch::ElasticsearchArgs;
use crate::pkg::net::parse_httpurl;
use reqwest::StatusCode;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

// A server that answers once, so the real reqwest transport of the target can be exercised without an Elasticsearch.
fn served(status: &str, body: &str) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let response = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = socket.read(&mut request);
        socket.write_all(response.as_bytes()).unwrap();
        let _ = socket.flush();
    });
    (format!("http://{address}"), server)
}

fn settings(url: &str) -> ElasticsearchArgs {
    ElasticsearchArgs {
        enable: true,
        url: parse_httpurl(url).unwrap(),
        index: "object-events".into(),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_elasticsearch_transport_carries_the_status_and_document_of_the_server() {
    let body = r#"{"name":"node-1","version":{"number":"7.17.3"}}"#;
    let (base, server) = served("200 OK", body);

    let response = send_request(reqwest::Client::new().get(format!("{base}/"))).unwrap();
    let status = response.status();
    let document = response.json().unwrap();
    server.join().unwrap();

    assert_eq!(status, StatusCode::OK);
    assert_eq!(document["version"]["number"], "7.17.3");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_elasticsearch_transport_keeps_the_error_status_of_the_server() {
    let (base, server) = served("404 Not Found", r#"{"error":{"type":"index_not_found_exception"}}"#);

    let response = send_request(reqwest::Client::new().get(format!("{base}/object-events"))).unwrap();
    let status = response.status();
    let document = response.json().unwrap();
    server.join().unwrap();

    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(document["error"]["type"], "index_not_found_exception");
}

// new_client_v7 keeps a credential pair out of the client unless both halves are configured: a half credential must
// never reach the server as basic auth.
fn authorization(username: &str, password: &str) -> Option<String> {
    let args = ElasticsearchArgs { username: username.into(), password: password.into(), ..settings("https://search.example:9200") };

    let request = new_client_v7(&args).req(reqwest::Method::GET, "/object-events", Duration::from_secs(7)).build().unwrap();
    request.headers().get(reqwest::header::AUTHORIZATION).map(|value| value.to_str().unwrap().to_owned())
}

#[test]
fn elasticsearch_authorizes_only_a_complete_credential_pair() {
    assert_eq!(authorization("archive", "pass").as_deref(), Some("Basic YXJjaGl2ZTpwYXNz"), "a configured pair is sent as basic auth");
    assert_eq!(authorization("archive", ""), None, "a username without a password is not sent");
    assert_eq!(authorization("", "pass"), None, "a password without a username is not sent");
}

#[test]
fn a_shared_transport_becomes_the_http_client_of_the_elasticsearch_client() {
    let args = ElasticsearchArgs { transport: Some(Arc::new(reqwest::Client::new())), ..settings("https://search.example:9200/") };

    let client: EsClientV7 = new_client_v7(&args);

    assert_eq!(client.base, "https://search.example:9200");
    assert!(client.username.is_empty());
}

#[test]
fn elasticsearch_refuses_a_document_format_it_cannot_name() {
    let args = ElasticsearchArgs { format: "parquet".into(), ..settings("https://search.example:9200") };

    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "format value unrecognized");
}