//! What the tests of the admin handlers share: a call as the handler gets it (to drive a handler without the router, with a
//! request context the test ends), a node the server proxies calls to, and a drive that is healing.
use super::server::{REGION, ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::rest_kit::{AdminCall, RestReq};
use crate::cmd::node;
use s3lite_config::internal::config::drive;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::cmd::healing_tracker::init_healing_tracker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    AppState, BucketMetadataStore, DataUsageCacheIO, HealingTrackerPersist, TierConfigEditing,
    payload_hash,
};
use s3lite_types::cmd::endpoint;
use s3lite_types::cmd::endpoint::{Endpoint, ProxyEndpoint, url};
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
use axum::body::Body;
use s3lite_ctx::Ctx;
use s3lite_s3client::signer::{SignParams, SignRequest, sign_v4_with};
use s3lite_testkit::http_server::HttpServer;
use s3lite_time::Timestamp;
use std::collections::HashMap;

/// A request signed as the root user, the way the handlers receive it.
fn signed_request(method: &str, path_and_query: &str, body: Vec<u8>) -> http::Request<Body> {
    let (path, query) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));
    let query_pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).map(|(key, value)| (key.into_owned(), value.into_owned())).collect();
    let payload_hash = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&body));
    let mut request = SignRequest { method: method.to_string(), host: "127.0.0.1:9000".to_string(), path: path.to_string(), query: query_pairs, headers: Vec::new() };
    request.set_header("x-amz-content-sha256", &payload_hash);
    sign_v4_with(&mut request, &SignParams::new(ROOT_ACCESS_KEY, ROOT_SECRET_KEY, "", REGION), "s3", &payload_hash, Timestamp::now());
    let mut builder = http::Request::builder().method(method).uri(path_and_query).header("host", "127.0.0.1:9000");
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    builder.body(Body::from(body)).unwrap()
}

/// A call of the root user with the route variables; its context is the one returned, so the test can end the request.
pub(crate) fn admin_call(server: &TestServer, method: &str, path_and_query: &str, variables: &[(&str, &str)]) -> (AdminCall, Ctx) {
    let ctx = Ctx::background().child();
    let vars: HashMap<String, String> = variables.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
    let call = AdminCall::new(server.app, "Test", RestReq::new(signed_request(method, path_and_query, Vec::new())), (ctx.clone(), vars));
    (call, ctx)
}

/// The node the server proxies to (the only other node of the cluster): calls that name it are sent to the HTTP server.
pub(crate) fn proxy_to(app: &'static AppState, node: &HttpServer) {
    let mut endpoint = Endpoint::default();
    endpoint.url.scheme = "http".to_string();
    endpoint.url.host = node.base().trim_start_matches("http://").to_string();
    *app.cells.rt.proxy_endpoints.write() = vec![ProxyEndpoint { endpoint, transport: None }];
}

/// The host (`ip:port`) of the HTTP server.
pub(crate) fn host_of(node: &HttpServer) -> String {
    node.base().trim_start_matches("http://").to_string()
}

/// The given number of drives of the pool are gone afterwards (their directories are removed): two of four drives leave
/// the set readable but not writable. The cache of the drive info (one second) shows it.
pub(crate) async fn lose_drives(server: &TestServer, pool: i64, count: usize) {
    let mut drives: Vec<String> = server.app.infra.drives.snapshot().into_iter().flatten().filter(|drive| drive.endpoint().pool_idx == pool).map(|drive| drive.endpoint().path.clone()).collect();
    drives.sort();
    for drive in &drives[..count] {
        std::fs::remove_dir_all(drive).expect("the drive is there");
    }
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
}

/// The drive is healing afterwards: it has the file a healing drive keeps, and the cache of the drive info (one second)
/// shows it.
pub(crate) async fn mark_healing(server: &TestServer, drive_index: usize) {
    let drive = server.app.infra.drives.snapshot().into_iter().flatten().nth(drive_index).expect("drive");
    let mut tracker = init_healing_tracker(drive, "heal-id", server.objects().sys_dirs());
    tracker.save(server.app, &Ctx::background()).await.expect("the healing tracker is saved");
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
}
