//! The edges of the configuration calls: the key of a subsystem and its target, a body of unknown length, a subsystem that
//! needs a restart, and each storage call of a change failing in turn.
use super::faulty_objects::FaultyObjects;
use super::server::TestServer;
use crate::admin_types;
use crate::cmd::rest_kit::{AdminCall, RestReq};
use crate::cmd::admin_handlers_config_kv::{config_body, parse_history_count, split_sub_sys_key};
use crate::cmd::peer_rest_server::reply;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::set;
use s3lite_services::cmd::{
    BucketConfigUpdates, ObjectIO, PoolDecommissionControl, RemoteTargetAdministration,
    ReplicationStatsUpdates,
};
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
use std::collections::HashMap;
use std::sync::Mutex;

#[test]
fn a_key_names_a_subsystem_with_its_default_target_with_a_target_or_with_none() {
    let split = |key: &str| split_sub_sys_key(key);
    assert_eq!(split("api"), ("api".to_string(), String::new()));
    assert_eq!(split("api:"), ("api".to_string(), admin_types::DEFAULT.to_string()));
    assert_eq!(split("logger_webhook:t1"), ("logger_webhook".to_string(), "t1".to_string()));
}

#[test]
fn the_count_of_the_history_is_ten_unless_it_is_given() {
    assert_eq!(parse_history_count(""), Ok(10));
    assert_eq!(parse_history_count("3"), Ok(3));
    assert!(parse_history_count("many").is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_of_unknown_length_is_refused() {
    let server = TestServer::start("config-chunked").await;
    let body = Body::from_stream(futures::stream::iter([Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"api requests_max=5"))]));
    let request = http::Request::builder().method("PUT").uri("/api/v1/config/kv").body(body).unwrap();
    let mut call = AdminCall::new(server.app, "Test", RestReq::new(request), (Ctx::background(), HashMap::new()));
    let refused = config_body(&mut call).await.err().expect("a body of unknown length");
    assert_eq!(refused.0.status(), 400);
    let mut sized = AdminCall::new(server.app, "Test", RestReq::new(http::Request::builder().header("content-length", "3").body(Body::from("abc")).unwrap()), (Ctx::background(), HashMap::new()));
    assert_eq!(config_body(&mut sized).await.ok().as_deref(), Some(&b"abc"[..]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subsystem_that_is_not_dynamic_asks_for_a_restart_when_it_is_reset() {
    let server = TestServer::start("config-static-reset").await;
    assert_eq!(server.put("/api/v1/config/kv", "region name=eu-west-1").await.status, 200);
    let reset = server.send(server.call("DELETE", "/api/v1/config/kv").body("region name")).await;
    assert_eq!((reset.status, reset.json()["restart"].as_bool()), (200, Some(true)), "{}", reset.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_without_a_subsystem_is_not_a_change() {
    let server = TestServer::start("config-no-subsystem").await;
    let reply = server.put("/api/v1/config/kv", "").await;
    assert_eq!(reply.status / 100, 4, "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_the_configuration_fails_with_each_storage_call_that_fails() {
    let server = TestServer::start("config-faulty").await;
    let objects = FaultyObjects::install(server.app);
    let set = objects.sweep(|| server.put("/api/v1/config/kv", "api requests_max=64")).await;
    let reset = objects.sweep(|| server.send(server.call("DELETE", "/api/v1/config/kv").body("api requests_max"))).await;
    let remove = objects.sweep(|| server.send(server.call("DELETE", "/api/v1/config/kv").body("region name"))).await;
    let whole = objects.sweep(|| server.put("/api/v1/config", "api requests_max=10")).await;
    let history = objects.sweep(|| server.get("/api/v1/config/history")).await;
    assert_eq!(set, [500; 3], "reading the configuration, saving it, saving the history");
    assert_eq!(reset, [500; 3]);
    assert_eq!(remove, [500; 3]);
    assert_eq!(whole, [500; 2], "saving the configuration, saving the history");
    assert_eq!(history, [500, 200, 200], "the listing is needed, the entries that cannot be read are left out");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_history_that_cannot_be_read_or_changed_is_not_restored_or_cleared() {
    let server = TestServer::start("config-history-faulty").await;
    let objects = FaultyObjects::install(server.app);
    let restore_id = Mutex::new(String::new());
    let make_history = || async {
        assert_eq!(server.put("/api/v1/config/kv", "api requests_max=20").await.status, 200);
        *restore_id.lock().unwrap() = server.get("/api/v1/config/history?count=1").await.json()[0]["restoreId"].as_str().expect("an entry").to_string();
    };
    let restore = objects.sweep_after(make_history, || async { server.put(&format!("/api/v1/config/history/{}", restore_id.lock().unwrap().clone()), "").await }).await;
    let delete_one = objects.sweep_after(make_history, || async { server.delete(&format!("/api/v1/config/history/{}", restore_id.lock().unwrap().clone())).await }).await;
    let delete_all = objects.sweep_after(make_history, || server.delete("/api/v1/config/history/all")).await;
    assert_eq!(restore, [500, 500, 500, 200], "reading the entry, the configuration, saving it; the entry that is left is no matter");
    assert_eq!(delete_one, [500]);
    assert_eq!(delete_all, [500; 6], "listing the entries, then deleting each");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_with_a_body_that_is_too_large_is_refused() {
    let server = TestServer::start("config-reset-large").await;
    let reply = server.send(server.call("DELETE", "/api/v1/config/kv").body(vec![b' '; 2 << 20])).await;
    assert_eq!(reply.status, 400, "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_history_entry_that_is_no_valid_configuration_is_not_restored() {
    let server = TestServer::start("config-history-invalid").await;
    let meta = server.objects().sys_dirs().meta().to_string();
    for (id, text) in [("00000000-0000-4000-8000-000000000001", "nosuchsystem a=b"), ("00000000-0000-4000-8000-000000000002", "scanner speed=turbo")] {
        server.put_object(&meta, &format!("config/history/{id}.kv"), text.as_bytes()).await;
        let restored = server.put(&format!("/api/v1/config/history/{id}"), "").await;
        assert_eq!(restored.status / 100, 4, "{text}: {}", restored.text());
    }
}
