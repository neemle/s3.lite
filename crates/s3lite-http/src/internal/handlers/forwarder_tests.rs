use bytes::Bytes;
use http::{Method, Request, Response, StatusCode, Version, header::HOST};

use super::*;

fn forwarded_request() -> Request<Bytes> {
    Request::builder()
        .method(Method::PUT)
        .uri("https://peer.example:9443/bucket/item")
        .version(Version::HTTP_2)
        .header(HOST, "objects.example")
        .extension(RemoteAddr("[fe80::2%eth0]:49321".into()))
        .extension(TlsInfo)
        .body(Bytes::from_static(b"object bytes"))
        .unwrap()
}

#[test]
fn proxy_rewrites_authority_and_keeps_the_body_and_connection_metadata() {
    let forwarder = new_forwarder(Forwarder::default());
    let incoming = forwarded_request();
    let outgoing = forwarder.outgoing_request(forwarded_request());
    assert_eq!(incoming.headers()[HOST], "objects.example");
    assert_eq!(outgoing.method(), Method::PUT);
    assert_eq!(outgoing.uri(), incoming.uri());
    assert_eq!(outgoing.version(), Version::HTTP_11);
    assert_eq!(outgoing.body(), incoming.body());
    assert_eq!(outgoing.headers()[HOST], "peer.example:9443");
    assert_eq!(outgoing.headers()[X_FORWARDED_HOST], "peer.example:9443");
    assert_eq!(outgoing.headers()[X_FORWARDED_PORT], "9443");
    assert_eq!(outgoing.headers()[X_FORWARDED_PROTO], "https");
    assert_eq!(outgoing.headers()[X_REAL_IP], "fe80::2");
}

#[test]
fn pass_host_preserves_the_original_host_and_existing_forwarding_values() {
    let forwarder =
        new_forwarder(Forwarder { pass_host: true, round_tripper: Some(reqwest::Client::new()), ..Default::default() });
    let mut incoming = forwarded_request();
    incoming.headers_mut().insert("x-forwarded-proto", http::HeaderValue::from_static("http"));
    incoming.headers_mut().insert("x-real-ip", http::HeaderValue::from_static("192.0.2.8"));
    let outgoing = forwarder.outgoing_request(incoming);
    assert_eq!(outgoing.headers()[HOST], "objects.example");
    assert_eq!(outgoing.headers()[X_FORWARDED_HOST], "objects.example");
    assert_eq!(outgoing.headers()[X_FORWARDED_PORT], "443");
    assert_eq!(outgoing.headers()[X_FORWARDED_PROTO], "http");
    assert_eq!(outgoing.headers()[X_REAL_IP], "192.0.2.8");
}

#[test]
fn forwarded_for_from_an_untrusted_peer_is_currently_retained_pending_dos_183() {
    let (trust, _error) = SourceTrust::lookup("none");
    let rewriter = HeaderRewriter { trust: Arc::new(trust), transport: None };
    let mut request = forwarded_request();
    request.headers_mut().insert("x-forwarded-for", http::HeaderValue::from_static("192.0.2.8"));
    rewriter.rewrite(&mut request);
    assert_eq!(request.headers()["x-forwarded-for"], "192.0.2.8");
}

#[test]
fn proxy_uses_plain_http_defaults_when_connection_metadata_is_absent() {
    let forwarder = new_forwarder(Forwarder::default());
    let incoming = Request::get("/bucket").body(Bytes::new()).unwrap();
    let outgoing = forwarder.outgoing_request(incoming);
    assert_eq!(outgoing.headers()[X_FORWARDED_PROTO], "http");
    assert_eq!(outgoing.headers()[X_FORWARDED_PORT], "80");
    assert!(!outgoing.headers().contains_key(X_REAL_IP));
    assert!(!outgoing.headers().contains_key(X_FORWARDED_HOST));
}

#[test]
fn a_host_without_a_port_number_gets_the_default_tls_forwarding_port() {
    let headers = http::HeaderMap::new();
    let request = SourceReq {
        headers: &headers,
        host: "storage.example:",
        remote: "",
        tls: true,
        trust: SourceTrust::any_peer(),
    };
    assert_eq!(forwarded_port_of(&request), "443");
}

#[tokio::test]
async fn proxy_failures_report_bad_gateway_or_use_the_configured_handler() {
    let messages = Arc::new(std::sync::Mutex::new(Vec::new()));
    let logged = messages.clone();
    let forwarder = new_forwarder(Forwarder {
        logger: Some(Arc::new(move |error| logged.lock().unwrap().push(error.to_string()))),
        ..Default::default()
    });
    let request = || Request::get("/relative-target").body(Bytes::new()).unwrap();
    let failed = forwarder.serve_http(request()).await;
    assert_eq!(failed.status(), StatusCode::BAD_GATEWAY);
    assert!(collected(failed).await.unwrap().is_empty());
    assert_eq!(messages.lock().unwrap().len(), 1);
    let mut forwarder = forwarder;
    forwarder.error_handler = Some(Arc::new(|incoming, error| {
        assert_eq!(incoming.uri().path(), "/relative-target");
        assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder());
        Response::builder().status(StatusCode::SERVICE_UNAVAILABLE).body(Body::from("retry")).unwrap()
    }));
    let failed = forwarder.serve_http(request()).await;
    assert_eq!(failed.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(collected(failed).await.unwrap(), "retry");
    assert_eq!(messages.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn proxy_failures_also_return_bad_gateway_when_no_logger_is_installed() {
    let forwarder = new_forwarder(Forwarder::default());
    let failure = forwarder.serve_http(Request::get("/relative-target").body(Bytes::new()).unwrap()).await;
    assert_eq!(failure.status(), StatusCode::BAD_GATEWAY);
    assert!(collected(failure).await.unwrap().is_empty());
}

#[tokio::test]
async fn an_upstream_response_relays_status_headers_and_body() {
    let expected = b"\0\xffz";
    let chunks = [Ok::<_, std::io::Error>(Bytes::from_static(&expected[..2])), Ok(Bytes::from_static(&expected[2..]))];
    let upstream = Response::builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header("Content-Range", "bytes 4-6/7")
        .header("content-length", expected.len())
        .body(reqwest::Body::wrap_stream(futures::stream::iter(chunks)))
        .unwrap();
    let forwarder = Forwarder::default();
    let request = forwarded_request();
    let response = forwarder.complete_request(&head_of(&request), Ok(reqwest::Response::from(upstream)));
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.headers()["content-range"], "bytes 4-6/7");
    assert_eq!(response.headers()["content-length"], "3");
    assert_eq!(collected(response).await.unwrap().as_ref(), expected);
}

#[tokio::test]
async fn a_failed_upstream_body_breaks_off_the_relayed_body() {
    let partial = Bytes::from_static(b"partial xml");
    let failure = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
    let body = reqwest::Body::wrap_stream(futures::stream::iter([Ok(partial), Err(failure)]));
    let upstream = Response::builder().status(StatusCode::OK).header("content-length", 20).body(body).unwrap();
    let request = forwarded_request();
    let response =
        Forwarder::default().complete_request(&head_of(&request), Ok(reqwest::Response::from(upstream)));
    assert_eq!(response.status(), StatusCode::OK);
    assert!(collected(response).await.is_err());
}

async fn collected(response: Response<Body>) -> Result<Bytes, axum::Error> {
    axum::body::to_bytes(response.into_body(), 1024).await
}

#[test]
fn an_upstream_body_declares_the_length_it_knows_and_an_empty_one_is_not_sent() {
    let mut headers = http::HeaderMap::new();
    assert!(upstream_body(&mut headers, Body::empty()).is_none());
    assert!(headers.is_empty());
    assert!(upstream_body(&mut headers, Body::from("part")).is_some());
    assert_eq!(headers[http::header::CONTENT_LENGTH], "4");
    headers.clear();
    let chunks = futures::stream::iter([Ok::<_, std::io::Error>(Bytes::from_static(b"part"))]);
    assert!(upstream_body(&mut headers, Body::from_stream(chunks)).is_some());
    assert!(headers.is_empty());
}

#[tokio::test]
async fn the_default_client_offers_a_tls_peer_http_1_1_only() {
    use tokio::io::AsyncReadExt as _;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let hello = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut head = [0; 5];
        socket.read_exact(&mut head).await.unwrap();
        let mut record = vec![0; usize::from(u16::from_be_bytes([head[3], head[4]]))];
        socket.read_exact(&mut record).await.unwrap();
        record
    });
    let request = Request::get(format!("https://{address}/object")).body(Body::empty()).unwrap();
    let response = new_forwarder(Forwarder::default()).serve_http(request).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let record = hello.await.unwrap();
    let offers = |protocol: &[u8]| record.windows(protocol.len()).any(|part| part == protocol);
    assert!(offers(b"\x08http/1.1"));
    assert!(!offers(b"\x02h2"));
}

async fn receive_upload(listener: tokio::net::TcpListener) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut received = Vec::new();
    while !received.ends_with(b"payload") {
        assert_ne!(socket.read_buf(&mut received).await.unwrap(), 0);
    }
    socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await.unwrap();
    String::from_utf8(received).unwrap()
}

#[tokio::test]
async fn the_default_client_sends_the_body_with_its_length_to_the_peer() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let uri = format!("http://{}/bucket/object", listener.local_addr().unwrap());
    let peer = tokio::spawn(receive_upload(listener));
    let request = Request::put(uri).body(Bytes::from_static(b"payload")).unwrap();
    let response = new_forwarder(Forwarder::default()).serve_http(request).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(peer.await.unwrap().contains("content-length: 7"));
}
