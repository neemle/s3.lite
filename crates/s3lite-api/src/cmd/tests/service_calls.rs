//! The service actions of the admin API (restart, stop, freeze, unfreeze), what they hand to the process, what a cluster adds
//! to their replies, and the update call that is never available.
use super::server::TestServer;
use crate::admin_types;
use anyhow::anyhow;
use crate::cmd::admin_handlers::{peer_service_result, service_action_signal};
use crate::cmd::admin_handlers_site_replication::failed;
use crate::cmd::peer_rest_server::reply;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AuthPorts, DataUsageCacheIO, IamStoreSlots, NotificationPeerErr, PoolDecommissionControl,
    ServiceSignal,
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
use crate::pkg::net as xnet;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

async fn signal_of(server: &TestServer) -> Option<ServiceSignal> {
    tokio::time::timeout(Duration::from_millis(300), server.app.life.service_signal_ch.recv()).await.ok().flatten()
}

fn peer_error(error: Option<String>) -> NotificationPeerErr {
    NotificationPeerErr { host: xnet::parse_host("10.0.0.2:9000").expect("a host"), err: error.map(|text| anyhow::anyhow!(text)) }
}

#[test]
fn an_action_names_its_signal_and_the_admin_action_that_allows_it() {
    for (action, signal) in [("restart", ServiceRestart), ("stop", ServiceStop), ("freeze", ServiceFreeze), ("unfreeze", ServiceUnFreeze)] {
        let (_, found, _) = service_action_signal(action).expect(action);
        assert_eq!(found, signal, "{action}");
    }
    assert_eq!(service_action_signal("freeze").map(|(_, _, allowed)| allowed), service_action_signal("unfreeze").map(|(_, _, allowed)| allowed), "freezing and unfreezing need the same action");
    assert!(service_action_signal("reboot").is_none());
}

#[test]
fn a_peer_that_waits_for_drives_says_which_and_one_that_failed_says_why() {
    let waiting = HashMap::from([("/mnt/hung".to_string(), admin_types::DiskMetrics::default())]);
    let text = serde_json::to_string(&waiting).unwrap();
    let hung = peer_service_result(&peer_error(Some(text.clone())), true);
    assert_eq!((hung.host.as_str(), hung.waiting_drives.keys().map(String::as_str).collect::<Vec<_>>(), hung.err.as_str()), ("10.0.0.2:9000", vec!["/mnt/hung"], ""));
    let not_asked = peer_service_result(&peer_error(Some(text.clone())), false);
    assert_eq!((not_asked.waiting_drives.len(), not_asked.err.as_str()), (0, text.as_str()), "a freeze does not ask for the waiting drives");
    let failed = peer_service_result(&peer_error(Some("connection refused".to_string())), true);
    assert_eq!((failed.waiting_drives.len(), failed.err.as_str()), (0, "connection refused"));
    let fine = peer_service_result(&peer_error(None), true);
    assert_eq!((fine.waiting_drives.len(), fine.err.as_str()), (0, ""));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_is_never_available_and_an_unknown_action_is_malformed() {
    let server = TestServer::start("service-update").await;
    assert_eq!(server.post("/api/v1/update", "").await.status, 405);
    let unknown = server.post("/api/v1/service/reboot", "").await;
    assert_eq!(unknown.status, 400, "{}", unknown.text());
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
    let denied = server.send(server.call("POST", "/api/v1/update").as_user("nobody", "nobody-secret-12")).await;
    assert_eq!(denied.status, 403, "{}", denied.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_and_a_stop_name_this_node_and_reach_the_process() {
    let server = TestServer::start("service-process").await;
    let restart = server.post("/api/v1/service/restart", "").await;
    assert_eq!(restart.status, 200, "{}", restart.text());
    let body = restart.json();
    assert_eq!((body["action"].as_str(), body["dryRun"].as_bool(), body["results"][0]["host"].as_str()), (Some("restart"), Some(false), Some("127.0.0.1")), "{body}");
    assert_eq!(signal_of(&server).await, Some(ServiceRestart));
    assert_eq!(server.post("/api/v1/service/stop", "").await.status, 200);
    assert_eq!(signal_of(&server).await, Some(ServiceStop));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dry_run_reports_the_node_and_hands_nothing_to_the_process() {
    let server = TestServer::start("service-dry-run").await;
    for action in ["restart", "stop"] {
        let reply = server.post(&format!("/api/v1/service/{action}?dry-run=true"), "").await;
        assert_eq!((reply.status, reply.json()["dryRun"].as_bool()), (200, Some(true)), "{action}: {}", reply.text());
        assert_eq!(signal_of(&server).await, None, "{action}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn freezing_and_unfreezing_count_the_frozen_calls() {
    let server = TestServer::start("service-freeze").await;
    let frozen = server.post("/api/v1/service/freeze", "").await;
    assert_eq!((frozen.status, frozen.json().get("results").is_none()), (200, true), "{}", frozen.text());
    assert_eq!(server.app.life.service_freeze_cnt.load(Ordering::SeqCst), 1);
    assert_eq!(server.post("/api/v1/service/unfreeze", "").await.status, 200);
    assert_eq!(server.app.life.service_freeze_cnt.load(Ordering::SeqCst), 0);
    assert_eq!(signal_of(&server).await, None, "nothing for the process");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_asks_its_peers_as_well() {
    let server = TestServer::start("service-cluster").await;
    server.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    let reply = server.post("/api/v1/service/restart?dry-run=true", "").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.json()["results"].as_array().map(Vec::len), Some(2), "this node and the peers (none): {}", reply.text());
}
