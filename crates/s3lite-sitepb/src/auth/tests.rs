use crate::{MAX_SKEW, skew_ok, token, verify};
use crate::KEY_HEADER;
use crate::backend_fixture_tests::SECRET;
use std::convert::Infallible;
use tower::Service as _;

#[test]
fn tokens_bind_the_secret_rpc_path_and_timestamp() {
    let signature = token("unit-secret", "/s3lite.site.v1.Site/Info", 1234);
    assert_eq!(signature.len(), 64);
    assert!(verify("unit-secret", "/s3lite.site.v1.Site/Info", 1234, &signature));
    assert!(!verify("other-secret", "/s3lite.site.v1.Site/Info", 1234, &signature));
    assert!(!verify("unit-secret", "/s3lite.site.v1.Site/Join", 1234, &signature));
    assert!(!verify("unit-secret", "/s3lite.site.v1.Site/Info", 1235, &signature));
    assert!(!verify("unit-secret", "/s3lite.site.v1.Site/Info", 1234, "not-hex"));
}

#[test]
fn skew_check_includes_the_limit_on_both_sides() {
    let limit = MAX_SKEW.as_nanos() as i64;
    assert!(skew_ok(10_000, 10_000 + limit));
    assert!(skew_ok(10_000 + limit, 10_000));
    assert!(!skew_ok(10_000, 10_001 + limit));
    assert!(!skew_ok(10_001 + limit, 10_000));
    assert!(skew_ok(i64::MIN, i64::MIN));
}

#[tokio::test]
async fn signed_service_adds_verifiable_headers_and_checks_inner_readiness() {
    let inner = tower::service_fn(|request: http::Request<()>| {
        std::future::ready(Ok::<_, Infallible>(request))
    });
    let mut signed = crate::Signed::new(inner, "unit-account", SECRET).unwrap();
    std::future::poll_fn(|context| signed.poll_ready(context)).await.unwrap();
    let request = http::Request::builder().uri("http://site.test/s3lite.site.v1.Site/Info").body(()).unwrap();
    let request = signed.call(request).await.unwrap();
    let time = request.headers()[crate::TIME_HEADER].to_str().unwrap().parse::<i64>().unwrap();
    assert_eq!(request.headers()[KEY_HEADER], "unit-account");
    assert!(verify(
        SECRET,
        "/s3lite.site.v1.Site/Info",
        time,
        request.headers()[crate::TOKEN_HEADER].to_str().unwrap()
    ));
}

#[test]
fn signed_construction_rejects_an_invalid_header_value() {
    assert!(crate::Signed::new((), "bad\naccount", SECRET).is_err());
}

#[tokio::test]
async fn in_memory_stream_constructor_is_lazy_until_a_call() {
    let (client_io, server_io) = tokio::io::duplex(32);
    let rpc = crate::over(client_io, "unit-account", SECRET).unwrap();
    drop(rpc);
    drop(server_io);
}
