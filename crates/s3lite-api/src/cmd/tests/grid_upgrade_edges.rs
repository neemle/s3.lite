//! The HTTP half of the grid handshake (`/minio/grid/`): who answers the request of a connection, the 101 of the protocol
//! switch or the status the grid refused it with, driven with handlers of the grid that do what a refusing, a switching and a
//! failing one do.
use crate::cmd::*;
use crate::internal::grid;
use crate::internal::http as xhttp;
use axum::body::Body;
use tower::ServiceExt;

const PATH: &str = "/minio/grid/test";

/// The reply of the route to a request that came through the server loop (it has the facts of the connection) or not.
async fn upgrade_reply(handler: grid::HttpHandlerFunc, with_connection: bool) -> (u16, Vec<(String, String)>) {
    let mut request = http::Request::builder().method("GET").uri(PATH).body(Body::empty()).unwrap();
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
