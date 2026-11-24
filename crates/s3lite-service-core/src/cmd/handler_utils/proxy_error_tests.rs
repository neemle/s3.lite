use super::*;
use s3lite_types::reloc::api_errors::APIError;

fn reply_of(status: i32) -> ProxiedReply {
    proxy_error_reply(&Ctx::background(), APIError { code: "SlowDown".into(), http_status_code: status, ..Default::default() }, "/bucket/key")
}

#[test]
fn the_reply_of_a_failed_proxying_asks_a_client_that_was_throttled_to_wait_and_keeps_a_sane_status() {
    for status in [503, 429] {
        let reply = reply_of(status);
        assert_eq!(reply.status, status);
        assert_eq!(reply.headers.get(::http::header::RETRY_AFTER).map(|value| value.as_bytes()), Some(&b"60"[..]), "{status}");
    }
    let plain = reply_of(404);
    assert_eq!(plain.status, 404);
    assert!(plain.headers.get(::http::header::RETRY_AFTER).is_none());
    assert_eq!(reply_of(0).status, 500, "a status that is no HTTP status is a server error");
    assert!(String::from_utf8_lossy(&plain.body).contains("<Error>"));
}

enum Answer {
    Status(u16),
    Down,
    Canceled,
}

struct Peer(Answer);

#[async_trait::async_trait]
impl s3lite_kernel::domain::kernel::roundtrip::RoundTripper for Peer {
    async fn round_trip_streaming(&self, request: ::http::Request<s3lite_kernel::domain::kernel::roundtrip::ReqBody>) -> anyhow::Result<::http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody>> {
        match &self.0 {
            Answer::Status(status) => Ok(::http::Response::builder().status(*status).header("x-seen-uri", request.uri().to_string()).body(s3lite_kernel::domain::kernel::roundtrip::full_body(Bytes::from_static(b"reply"))).unwrap()),
            Answer::Down => Err(anyhow::anyhow!("the peer is down")),
            Answer::Canceled => Err(s3lite_ctx::CtxError::Canceled.into()),
        }
    }
}

fn endpoint(host: &str, answer: Answer) -> ProxyEndpoint {
    ProxyEndpoint { endpoint: s3lite_types::cmd::Endpoint { url: s3lite_urlkit::URL { host: host.into(), ..Default::default() }, ..Default::default() }, transport: Some(std::sync::Arc::new(Peer(answer))) }
}

fn head() -> ReqHead {
    ReqHead::new(&::http::Method::GET, &"/bucket/key".parse::<::http::Uri>().unwrap(), &::http::HeaderMap::new(), "10.0.0.1:1234", false)
}

#[tokio::test]
async fn a_request_is_proxied_to_the_peer_and_the_failure_of_the_peer_is_a_reply_only_when_asked_for() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    let pc = ProxyCtx { rt: app.host_ports(), ctx: &ctx };
    let (done, reply) = proxy_request(&pc, &head(), &Bytes::new(), endpoint("peer:9000", Answer::Status(200)), false).await;
    let reply = reply.expect("the reply of the peer");
    assert!(done && reply.status == 200 && reply.body == b"reply");
    assert_eq!(reply.headers.get("x-seen-uri").unwrap(), "http://peer:9000/bucket/key");

    // a cluster with TLS is asked over https
    app.cells.rt.is_tls.store(true, std::sync::atomic::Ordering::SeqCst);
    let (_, reply) = proxy_request(&pc, &head(), &Bytes::new(), endpoint("peer:9000", Answer::Status(200)), false).await;
    assert_eq!(reply.unwrap().headers.get("x-seen-uri").unwrap(), "https://peer:9000/bucket/key");
    app.cells.rt.is_tls.store(false, std::sync::atomic::Ordering::SeqCst);

    // a peer that is down, an endpoint that is no host, a caller that gave up
    for answer in [Answer::Down, Answer::Canceled] {
        let (done, reply) = proxy_request(&pc, &head(), &Bytes::new(), endpoint("peer:9000", answer), false).await;
        assert!(!done && reply.is_none());
    }
    let (done, reply) = proxy_request(&pc, &head(), &Bytes::new(), endpoint("peer:9000", Answer::Down), true).await;
    assert!(!done && reply.expect("the error as a reply").status >= 400);
    let (done, reply) = proxy_request(&pc, &head(), &Bytes::new(), endpoint("not a host", Answer::Status(200)), true).await;
    assert!(!done && reply.is_some());
}
