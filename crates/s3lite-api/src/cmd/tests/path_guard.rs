//! The path guard of the internode surfaces: a request that names `.` or `..` in its path or in a query value never reaches
//! the handler, a delimiter may carry them.
use crate::cmd::rest_kit::bad_path_layer;
use axum::body::Body;
use axum::routing::any;
use tower::ServiceExt;

async fn status_of(uri: &str) -> u16 {
    let router = axum::Router::new().route("/{*rest}", any(|| async { "reached" })).layer(axum::middleware::from_fn(bad_path_layer));
    router.oneshot(http::Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap().status().as_u16()
}

#[tokio::test]
async fn a_request_that_climbs_out_of_the_drive_is_refused() {
    for uri in ["/volume/..", "/volume/%2e%2e/etc", "/a/./b", "/volume/file?path=../escape", "/volume/file?path=a/../b", "/v?x=%2E%2E"] {
        assert_eq!(status_of(uri).await, 400, "{uri}");
    }
}

#[tokio::test]
async fn an_ordinary_request_and_a_delimiter_with_dots_pass() {
    for uri in ["/volume/file", "/volume/a.b/c..d", "/volume/file?path=dir/name&x=y", "/volume/file?delimiter=..", "/volume/file?delimiter=./"] {
        assert_eq!(status_of(uri).await, 200, "{uri}");
    }
}
