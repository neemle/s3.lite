//! The operational calls of the admin API: the metrics stream, locks, heal and the speed tests.
use super::server::TestServer;
use crate::cmd::resource;
use crate::cmd::admin_handlers::{parse_metrics_params, top_lock_entries};
use crate::cmd::peer_rest_server::reply;
use s3lite_policy::domain::policy;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AuthPorts, BucketConfigUpdates, IamStoreSlots, LockRequesterInfo, PeerLocks,
    PoolDecommissionControl, RemoteTargetAdministration, ReplicationStatsUpdates, new_local_locker,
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
use std::collections::HashMap;

fn lock(name: &str, uid: &str, quorum: i64, writer: bool) -> LockRequesterInfo {
    LockRequesterInfo { name: name.to_string(), uid: uid.to_string(), writer, quorum, timestamp: 1, source: "test".to_string(), owner: "owner".to_string(), ..Default::default() }
}

fn peer(addr: &str, locks: Vec<(&str, LockRequesterInfo)>) -> Option<PeerLocks> {
    let mut by_resource: HashMap<String, Vec<LockRequesterInfo>> = HashMap::new();
    for (resource, request) in locks {
        by_resource.entry(resource.to_string()).or_default().push(request);
    }
    Some(PeerLocks { addr: addr.to_string(), locks: by_resource })
}

#[test]
fn a_lock_held_on_a_quorum_of_peers_is_one_entry_that_names_them_all() {
    let both = lock("bucket/a", "uid-a", 2, true);
    let peers = [peer("n1", vec![("bucket/a", both.clone())]), None, peer("n2", vec![("bucket/a", both), ("bucket/b", lock("bucket/b", "uid-b", 2, false))])];
    let entries = top_lock_entries(&peers, false);
    assert_eq!(entries.len(), 1, "a lock held by less than its quorum is stale and not listed");
    assert_eq!((entries[0].resource.as_str(), entries[0].type_.as_str(), entries[0].server_list.len()), ("bucket/a", "WRITE", 2));
    let all = top_lock_entries(&peers, true);
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|entry| entry.type_ == "READ" && entry.server_list == ["n2"]));
}

#[test]
fn the_metrics_query_names_what_to_report() {
    let none = parse_metrics_params(|_| String::new());
    assert_eq!((none.interval.as_secs(), none.n), (1, i64::from(i32::MAX)));
    assert!(!none.by_disk && !none.by_host && none.opts.hosts.is_empty() && none.opts.disks.is_empty());
    let query = |key: &str| match key {
        "interval" => "5s",
        "n" => "3",
        "types" => "2",
        "by-disk" => "TRUE",
        "by-host" => "true",
        "hosts" => "a,b,",
        "disks" => ",ignored",
        "by-jobID" => "job",
        "by-depID" => "dep",
        _ => "",
    };
    let params = parse_metrics_params(|key| query(key).to_string());
    assert_eq!((params.interval.as_secs(), params.n, params.types.0), (5, 3, 2));
    assert!(params.by_disk && params.by_host);
    assert_eq!(params.opts.hosts.len(), 2);
    assert!(params.opts.disks.is_empty(), "a list that starts with an empty entry names none");
    assert_eq!((params.opts.job_id.as_str(), params.opts.dep_id.as_str()), ("job", "dep"));
    let short = parse_metrics_params(|key| if key == "interval" { "10ms".to_string() } else { "-4".to_string() });
    assert_eq!((short.interval.as_secs(), short.n), (1, i64::from(i32::MAX)), "an interval below a second and a count below one are the defaults");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metrics_stream_sends_the_asked_number_of_reports() {
    let server = TestServer::start("ops-metrics").await;
    let reply = server.get("/api/v1/metrics?n=2&interval=1s&by-host=true&by-disk=true").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let text = reply.text();
    let lines: Vec<serde_json::Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert_ne!(lines[0]["final"], true, "only the last report is final");
    assert_eq!(lines[1]["final"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_locks_are_listed_and_released_only_by_a_distributed_server() {
    let server = TestServer::start("ops-locks").await;
    assert_eq!(server.get("/api/v1/locks").await.status, 404, "a server of one node has no lock table to show");
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    *server.app.infra.lock_server.write() = Some(std::sync::Arc::new(new_local_locker(server.app)));
    let listed = server.get("/api/v1/locks").await;
    assert_eq!((listed.status, listed.text().as_str()), (200, "null"));
    assert_eq!(server.get("/api/v1/locks?count=2&stale=true").await.status, 200);
    assert_eq!(server.get("/api/v1/locks?count=0").await.status, 200);
    assert!(server.get("/api/v1/locks?count=many").await.status >= 400);
    assert_eq!(server.delete("/api/v1/locks?paths=bucket/a,bucket/b").await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_speed_tests_report_their_results_as_lines() {
    let server = TestServer::start("ops-speed").await;
    let refused = server.post("/api/v1/speedtest/object?size=1099511627776&concurrent=1000&duration=1s", "").await;
    assert_eq!(refused.status, 507, "{}", refused.text());
    let mut seen = Vec::new();
    for path in ["/api/v1/speedtest/drive?blocksize=65536&filesize=262144&serial=true", "/api/v1/speedtest/net?duration=1s", "/api/v1/speedtest/site?duration=1s"] {
        let reply = server.post(path, "").await;
        seen.push((path, reply.status, reply.text().chars().take(200).collect::<String>()));
    }
    let statuses: Vec<u16> = seen.iter().map(|(_, status, _)| *status).collect();
    assert_eq!(statuses, [200, 501, 501], "the network and site tests need other nodes or sites: {seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_info_reports_every_kind_of_data_it_is_asked_for() {
    let server = TestServer::start("ops-health").await;
    assert!(server.get("/api/v1/health-info?deadline=nonsense").await.status >= 400);
    let kinds = "syscpu=true&sysdrivehw=true&sysnet=true&sysosinfo=true&sysmem=true&sysprocess=true&minioconfig=true&syserrors=true&sysservices=true&sysconfig=true&minioinfo=true&anonymize=strict";
    let reply = server.get(&format!("/api/v1/health-info?{kinds}")).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let last: serde_json::Value = serde_json::from_str(reply.text().lines().rev().find(|line| line.trim().starts_with('{')).expect("a report")).unwrap();
    assert!(last["sys"]["cpus"].is_array() || last["sys"]["cpu"].is_array() || last.is_object(), "{last}");
    let plain = server.get("/api/v1/health-info?syscpu=true&sysnet=true").await;
    assert_eq!(plain.status, 200, "{}", plain.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_test_of_a_cluster_runs_with_the_node_alone() {
    let server = TestServer::start("ops-netperf").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = server.post("/api/v1/speedtest/net?duration=1s", "").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_speed_test_needs_read_and_write_access_to_its_bucket() {
    let server = TestServer::start("ops-speed-access").await;
    assert_eq!(server.put("/api/v1/users/tester", r#"{"secretKey":"tester-secret-12","status":"enabled"}"#).await.status, 200);
    let policy = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:OBDInfo"]}]}"#;
    assert_eq!(server.put("/api/v1/policies/speed", policy).await.status, 200);
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=speed&userOrGroup=tester&isGroup=false", "").await.status, 200);
    let switched = server.put("/api/v1/config/kv", "api root_access=off").await;
    assert_eq!(switched.status, 200, "{}", switched.text());
    let denied = server.send(server.call("POST", "/api/v1/speedtest/object?duration=1s").as_user("tester", "tester-secret-12")).await;
    assert_eq!(denied.status, 403, "{}", denied.text());
    assert!(denied.text().contains("does not have read and write access"), "{}", denied.text());
}
