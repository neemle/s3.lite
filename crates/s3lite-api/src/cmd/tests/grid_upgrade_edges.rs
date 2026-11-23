//! The HTTP half of the grid handshake (`/minio/grid/`): who answers the request of a connection, the 101 of the protocol
//! switch or the status the grid refused it with, driven with handlers of the grid that do what a refusing, a switching and a
//! failing one do.
use axum::http::header;
use crate::cmd::routers::grid_route;
use s3lite_services::cmd::{PoolDecommissionControl, TierLookup};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::grid;
use crate::internal::http as xhttp;
use axum::body::Body;
use tower::ServiceExt;

const PATH: &str = "/minio/grid/test";

/// The reply of the route to a request that came through the server loop (it has the facts of the connection) or not.
async fn upgrade_reply(handler: grid::HttpHandlerFunc, with_connection: bool) -> (u16, Vec<(String, String)>) {
    let request = http::Request::builder().method("GET").uri(PATH).body(Body::empty()).unwrap();
    upgrade_reply_to(handler, request, with_connection).await
}

async fn upgrade_reply_to(handler: grid::HttpHandlerFunc, mut request: http::Request<Body>, with_connection: bool) -> (u16, Vec<(String, String)>) {
    if with_connection {
        request.extensions_mut().insert(xhttp::ConnMeta::detached());
    }
    let response = grid_route(PATH, handler).oneshot(request).await.unwrap();
    let headers = response.headers().iter().map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string())).collect();
    (response.status().as_u16(), headers)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_did_not_come_through_the_server_is_an_internal_error() {
    let handler: grid::HttpHandlerFunc = std::sync::Arc::new(|_| Box::pin(async { panic!("the grid is not asked") }));
    assert_eq!(upgrade_reply(handler, false).await.0, 500);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_the_grid_refuses_is_answered_with_its_status_and_headers() {
    let handler: grid::HttpHandlerFunc = std::sync::Arc::new(|_| Box::pin(async { grid::HttpResponse { status: 426, header: vec![("Sec-WebSocket-Version".to_string(), "13".to_string())] } }));
    let (status, headers) = upgrade_reply(handler, true).await;
    assert_eq!(status, 426);
    assert!(headers.contains(&("sec-websocket-version".to_string(), "13".to_string())), "{headers:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_switch_of_the_protocol_is_answered_once_whatever_the_grid_says_after_it() {
    let handler: grid::HttpHandlerFunc = std::sync::Arc::new(|request: grid::HttpRequest| {
        Box::pin(async move {
            let switch = request.upgrade.lock().take().expect("the request can be switched");
            drop(switch(vec![("Upgrade".to_string(), "websocket".to_string())]));
            grid::HttpResponse::status(500)
        })
    });
    let (status, headers) = upgrade_reply(handler, true).await;
    assert_eq!(status, 101, "the switch answered first: the status the grid ends with is not sent");
    assert!(headers.contains(&("upgrade".to_string(), "websocket".to_string())), "{headers:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grid_that_fails_before_it_answers_is_an_internal_error() {
    let handler: grid::HttpHandlerFunc = std::sync::Arc::new(|_| Box::pin(async { panic!("the grid failed") }));
    assert_eq!(upgrade_reply(handler, true).await.0, 500);
}

/// Waits until the slot holds a value.
async fn until_set<T: Clone>(slot: &std::sync::Arc<parking_lot::Mutex<Option<T>>>) -> T {
    for _ in 0..200 {
        if let Some(value) = slot.lock().clone() {
            return value;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("the grid did not get to the end of its handshake");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_is_gone_before_the_switch_completes_ends_the_handshake_with_that_reason() {
    let outcome = std::sync::Arc::new(parking_lot::Mutex::new(None));
    let recorded = outcome.clone();
    let handler: grid::HttpHandlerFunc = std::sync::Arc::new(move |request: grid::HttpRequest| {
        let recorded = recorded.clone();
        Box::pin(async move {
            let switch = request.upgrade.lock().take().expect("the request can be switched");
            // the request is answered by now: nobody hands the connection over any more
            let connection = switch(Vec::new()).await;
            *recorded.lock() = Some(connection.err().map(|error| error.to_string()));
            grid::HttpResponse::status(500)
        })
    });
    let (status, _) = upgrade_reply(handler, true).await;
    assert_eq!(status, 101);
    let reason = until_set(&outcome).await;
    assert_eq!(reason.as_deref(), Some("http: connection closed before the upgrade completed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_headers_of_a_request_reach_the_grid_in_the_spelling_of_go_with_repeated_ones_joined() {
    let seen = std::sync::Arc::new(parking_lot::Mutex::new(None));
    let recorded = seen.clone();
    let handler: grid::HttpHandlerFunc = std::sync::Arc::new(move |request: grid::HttpRequest| {
        let recorded = recorded.clone();
        Box::pin(async move {
            *recorded.lock() = Some(request.header);
            grid::HttpResponse::status(403)
        })
    });
    let request = http::Request::builder().method("GET").uri(PATH).header("sec-websocket-key", "key").header("x-repeated", "first").header("x-repeated", "second").body(Body::empty()).unwrap();
    let (status, _) = upgrade_reply_to(handler, request, true).await;
    assert_eq!(status, 403);
    let header = until_set(&seen).await;
    assert_eq!(header.get("Sec-Websocket-Key").map(String::as_str), Some("key"));
    assert_eq!(header.get("X-Repeated").map(String::as_str), Some("first, second"));
}
