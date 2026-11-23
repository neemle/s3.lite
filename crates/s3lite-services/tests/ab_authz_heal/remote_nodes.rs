//! The state of the other nodes of the cluster as the server info reports it, and the HTTP load the background heal gives way to.
//! The nodes are small servers of the test that answer the liveness probe (or fail to).
use s3lite_heal::{active_listeners, current_httpio, wait_for_low_http_req};
use s3lite_iam::IamStoreSlots;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{AppState, get_local_server_property, set_http_server};
use s3lite_types::cmd::endpoint::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::admin_types;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// How the node answers a request.
#[derive(Clone, Copy)]
pub(crate) enum Answer {
    Live,
    Broken,
    Silent,
}

/// One connection of a node: it reads the request and answers it as `answer` says (or never does).
async fn serve_connection(mut connection: tokio::net::TcpStream, answer: Answer) {
    let mut request = [0u8; 4096];
    let _ = connection.read(&mut request).await;
    let reply: &[u8] = match answer {
        Answer::Live => b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        Answer::Broken => b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        Answer::Silent => {
            tokio::time::sleep(Duration::from_secs(30)).await;
            return;
        }
    };
    let _ = connection.write_all(reply).await;
    let _ = connection.shutdown().await;
}

/// A node on a port of its own; every connection is served as `answer` says.
pub(crate) async fn node(answer: Answer) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let serving = tokio::spawn(async move {
        loop {
            let Ok((connection, _)) = listener.accept().await else { return };
            tokio::spawn(serve_connection(connection, answer));
        }
    });
    (address, serving)
}

fn pool_of_node(address: &str) -> EndpointServerPools {
    let mut endpoints = Endpoints::default();
    endpoints.push(new_endpoint(&format!("http://{address}/drive")).expect("remote endpoint"));
    EndpointServerPools(vec![PoolEndpoints { endpoints, ..Default::default() }])
}

fn network_of(properties: &admin_types::ServerProperties, address: &str) -> Option<String> {
    properties.network.get(address).cloned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_answers_the_liveness_probe_is_online() {
    let (address, serving) = node(Answer::Live).await;
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let properties = get_local_server_property(bare, pool_of_node(&address), None, false).await;
    assert_eq!(network_of(&properties, &address), Some(admin_types::ITEM_ONLINE.to_string()));
    serving.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_answers_with_an_error_status_is_still_online() {
    let (address, serving) = node(Answer::Broken).await;
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let properties = get_local_server_property(bare, pool_of_node(&address), None, false).await;
    assert_eq!(network_of(&properties, &address), Some(admin_types::ITEM_ONLINE.to_string()), "the probe asks whether the node is reachable");
    serving.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_does_not_answer_in_time_is_not_online() {
    let (address, serving) = node(Answer::Silent).await;
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let properties = get_local_server_property(bare, pool_of_node(&address), None, false).await;
    let state = network_of(&properties, &address);
    assert!(state.is_some() && state != Some(admin_types::ITEM_ONLINE.to_string()), "{state:?}");
    serving.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_http_load_is_the_requests_in_flight_less_the_trace_listeners() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let server = Arc::new(s3lite_services::internal::http::new_server(Vec::new()));
    set_http_server(&app.infra, &app.life, Some(server.clone()));
    server.request_count.store(7, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(current_httpio(app), 7 - active_listeners(&app.tele));
    wait_for_low_http_req(app).await;
    set_http_server(&app.infra, &app.life, None);
    assert_eq!(current_httpio(app), 0);
}
