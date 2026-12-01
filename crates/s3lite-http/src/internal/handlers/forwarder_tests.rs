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
    let outgoing = forwarder.outgoing_request(&incoming);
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
    let outgoing = forwarder.outgoing_request(&incoming);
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
    let outgoing = forwarder.outgoing_request(&incoming);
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
    assert!(failed.body().is_empty());
    assert_eq!(messages.lock().unwrap().len(), 1);
    let mut forwarder = forwarder;
    forwarder.error_handler = Some(Arc::new(|incoming, error| {
        assert_eq!(incoming.uri().path(), "/relative-target");
        assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder());
        Response::builder().status(StatusCode::SERVICE_UNAVAILABLE).body(Bytes::from_static(b"retry")).unwrap()
    }));
    let failed = forwarder.serve_http(request()).await;
    assert_eq!(failed.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(failed.body().as_ref(), b"retry");
    assert_eq!(messages.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn proxy_failures_also_return_bad_gateway_when_no_logger_is_installed() {
    let forwarder = new_forwarder(Forwarder::default());
    let failure = forwarder.serve_http(Request::get("/relative-target").body(Bytes::new()).unwrap()).await;
    assert_eq!(failure.status(), StatusCode::BAD_GATEWAY);
    assert!(failure.body().is_empty());
}

#[tokio::test]
async fn a_buffered_upstream_response_relays_status_headers_and_body() {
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
    let response = forwarder.complete_request(&request, Ok(reqwest::Response::from(upstream))).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.headers()["content-range"], "bytes 4-6/7");
    assert_eq!(response.headers()["content-length"], "3");
    assert_eq!(response.body().as_ref(), expected);
}

#[tokio::test]
async fn a_failed_upstream_body_returns_the_proxy_error_after_partial_data() {
    let partial = Bytes::from_static(b"partial xml");
    let failure = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
    let body = reqwest::Body::wrap_stream(futures::stream::iter([Ok(partial), Err(failure)]));
    let upstream = Response::builder().status(StatusCode::OK).header("content-length", 20).body(body).unwrap();
    let request = forwarded_request();
    let response = Forwarder::default().complete_request(&request, Ok(reqwest::Response::from(upstream))).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert!(!response.headers().contains_key("content-length"));
    assert!(response.body().is_empty());
}
