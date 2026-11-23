//! The replication calls of a bucket that need a target that answers or fails in a chosen way: the check of the credentials against
//! an S3 target that is no s3.lite (it accepts the probe objects), against targets that deny one step of the probe, a target of a
//! rule that is not registered or has no object lock, a target on this very server; the reset when its target went away or the
//! store fails; the reset status when the store fails; the bandwidth in the metrics.
use super::faulty_objects::FaultyObjects;
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::admin_bucket_handlers::part_06_replication_ops::json_reply;
use crate::cmd::rest_kit::{AdminCall, RestReq};
use crate::cmd::bucket;
use crate::cmd::admin_handlers_site_replication::failed;
use crate::cmd::peer_rest_server::reply;
use s3lite_kernel::domain::kernel::arn;
use s3lite_metacache::cmd::metacache_set::lock;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_s3client::pkg::set;
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, AppState, BUCKET_REPLICATION_CONFIG, BucketConfigUpdates,
    BucketMetadataRegistry, DataUsageCacheIO, HealingTrackerPersist, IamStoreSlots, ObjectIO,
    PoolDecommissionControl, ReplicationStatsUpdates, SrDepsPorts, TierLookup, metrics, passes,
    target,
};
use s3lite_types::cmd::endpoint;
use s3lite_types::prelude::Result;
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
use s3lite_xmlio as xml;
use axum::body::Body;
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Req, Resp};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const VERSIONING_ENABLED: &str = r#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>"#;
const ACCESS_DENIED: &str = r#"<Error><Code>AccessDenied</Code><Message>Access Denied.</Message><RequestId>1</RequestId></Error>"#;

fn target_json(endpoint: &str, source_bucket: &str, target_bucket: &str) -> String {
    format!(
        r#"{{"sourcebucket":"{source_bucket}","endpoint":"{endpoint}","credentials":{{"accessKey":"{ROOT_ACCESS_KEY}","secretKey":"{ROOT_SECRET_KEY}"}},"targetbucket":"{target_bucket}","secure":false,"type":"replication","region":"us-east-1","bandwidth":0}}"#
    )
}

/// The replication config of a bucket: the role is the legacy target of the whole config, the destination the one of the rule.
fn config_xml(role: &str, destination: &str, existing_objects: &str) -> String {
    format!(
        r#"<ReplicationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Role>{role}</Role><Rule><ID>r1</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{destination}</Bucket></Destination><ExistingObjectReplication><Status>{existing_objects}</Status></ExistingObjectReplication></Rule></ReplicationConfiguration>"#
    )
}

/// A config of rules (status, destination, priority) with the role (none when it is empty).
fn rules_xml(role: &str, rules: &[(&str, &str, u32)]) -> String {
    let rules: String = rules
        .iter()
        .enumerate()
        .map(|(index, (status, destination, priority))| {
            format!(
                r#"<Rule><ID>r{index}</ID><Status>{status}</Status><Priority>{priority}</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{destination}</Bucket></Destination><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule>"#
            )
        })
        .collect();
    let role = if role.is_empty() { String::new() } else { format!("<Role>{role}</Role>") };
    format!(r#"<ReplicationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/">{role}{rules}</ReplicationConfiguration>"#)
}

async fn versioned_bucket(server: &TestServer, name: &str, lock: bool) {
    let options = MakeBucketOptions { versioning_enabled: true, lock_enabled: lock, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), name, options).await.expect("bucket");
}

async fn set_config(server: &TestServer, bucket: &str, xml: String) {
    server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), bucket, BUCKET_REPLICATION_CONFIG, xml.into_bytes()).await.expect("the replication config");
}

/// The ARN of a remote target that the source server set for the bucket.
async fn set_target(source: &TestServer, endpoint: &str, (source_bucket, target_bucket): (&str, &str)) -> String {
    let set = source.put(&format!("/api/v1/buckets/{source_bucket}/replication-targets"), target_json(endpoint, source_bucket, target_bucket)).await;
    assert_eq!(set.status, 200, "{}", set.text());
    set.json()["arn"].as_str().unwrap_or_else(|| panic!("no arn in {}", set.text())).to_string()
}

/// An S3 target that is no s3.lite: it answers the health probe, the bucket, its versioning and the probe objects; the probe call
/// whose number (counted from 1 over the puts and deletes) is `denied` is answered with an access denied.
struct ScriptedTarget {
    server: HttpServer,
    denied: Arc<AtomicUsize>,
    calls: Arc<AtomicUsize>,
    /// The versioning of the bucket is not readable any more.
    versioning_denied: Arc<AtomicBool>,
}

fn scripted_target() -> ScriptedTarget {
    let (denied, calls, versioning_denied) = (Arc::new(AtomicUsize::new(usize::MAX)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let (denied_in_server, calls_in_server, versioning_in_server) = (denied.clone(), calls.clone(), versioning_denied.clone());
    let server = HttpServer::start(move |_, request| answer(request, (&denied_in_server, &calls_in_server), &versioning_in_server));
    ScriptedTarget { server, denied, calls, versioning_denied }
}

fn answer(request: &Req, (denied, calls): (&AtomicUsize, &AtomicUsize), versioning_denied: &AtomicBool) -> Resp {
    let segments = request.path().trim_matches('/').split('/').count();
    let xml = |body: &str| Resp { status: 200, headers: vec![("Content-Type".into(), "application/xml".into())], body: body.as_bytes().to_vec() };
    if request.path() == "/minio/health/live" || request.method == "HEAD" {
        return Resp::empty(200);
    }
    if segments == 1 {
        if request.target.contains("versioning") && versioning_denied.load(Ordering::SeqCst) {
            return Resp { status: 403, headers: vec![("Content-Type".into(), "application/xml".into())], body: ACCESS_DENIED.as_bytes().to_vec() };
        }
        return if request.target.contains("versioning") { xml(VERSIONING_ENABLED) } else { xml("") };
    }
    // an object of the target: the probe
    let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
    if call == denied.load(Ordering::SeqCst) {
        return Resp { status: 403, headers: vec![("Content-Type".into(), "application/xml".into())], body: ACCESS_DENIED.as_bytes().to_vec() };
    }
    if request.method == "PUT" {
        return Resp { status: 200, headers: vec![("ETag".into(), "\"d41d8cd98f00b204e9800998ecf8427e\"".into()), ("x-amz-version-id".into(), "probe-version".into())], body: Vec::new() };
    }
    Resp::empty(204)
}

fn endpoint_of(target: &ScriptedTarget) -> String {
    target.server.base().trim_start_matches("http://").to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_accepts_the_probe_objects_passes_and_one_that_denies_a_step_fails_with_that_step() {
    let source = TestServer::start("repl-probe").await;
    versioned_bucket(&source, "docs", false).await;
    let target = scripted_target();
    let arn = set_target(&source, &endpoint_of(&target), ("docs", "copy")).await;
    set_config(&source, "docs", config_xml(&arn, &arn, "Enabled")).await;

    let passed = source.get("/api/v1/buckets/docs/replication/check").await;
    assert_eq!(passed.status, 200, "{}", passed.text());
    let probes: Vec<(String, Option<String>)> = target.server.requests().into_iter().filter(|request| request.method == "PUT" || request.method == "DELETE").map(|request| (request.method.clone(), request.query("versionId"))).collect();
    let methods: Vec<&str> = probes.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(methods, ["PUT", "DELETE", "DELETE"], "an object, the delete marker and the version of it");
    assert_eq!(probes[1..], [("DELETE".to_string(), Some("probe-version".to_string())), ("DELETE".to_string(), Some("probe-version".to_string()))], "both deletes name the version the target answered");

    let steps = [(1, "s3:ReplicateObject permissions missing"), (2, "s3:ReplicateDelete permissions missing"), (3, "s3:ReplicateDelete/s3:DeleteObject permissions missing")];
    for (step, message) in steps {
        target.calls.store(0, Ordering::SeqCst);
        target.denied.store(step, Ordering::SeqCst);
        let denied = source.get("/api/v1/buckets/docs/replication/check").await;
        assert_eq!(denied.status, 400, "step {step}: {}", denied.text());
        assert!(denied.text().contains(message), "step {step}: {}", denied.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_refuses_a_config_that_is_not_valid_and_a_target_whose_versioning_cannot_be_read() {
    let source = TestServer::start("repl-check-invalid").await;
    versioned_bucket(&source, "docs", false).await;
    let target = scripted_target();
    let arn = set_target(&source, &endpoint_of(&target), ("docs", "copy")).await;
    // two rules with the priority of one
    set_config(&source, "docs", rules_xml(&arn, &[("Enabled", &arn, 1), ("Enabled", &arn, 1)])).await;
    let same_priority = source.get("/api/v1/buckets/docs/replication/check").await;
    assert_eq!(same_priority.status, 400, "{}", same_priority.text());
    assert!(same_priority.text().contains("priority"), "{}", same_priority.text());
    set_config(&source, "docs", config_xml(&arn, &arn, "Enabled")).await;
    target.versioning_denied.store(true, Ordering::SeqCst);
    let unreadable = source.get("/api/v1/buckets/docs/replication/check").await;
    assert_eq!(unreadable.status, 400, "{}", unreadable.text());
    assert!(unreadable.text().contains("Replication validation failed on target"), "{}", unreadable.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_refuses_a_rule_with_a_target_that_is_not_registered_or_has_no_object_lock() {
    let source = TestServer::start_listening("repl-check-rules").await;
    let target = TestServer::start_listening("repl-check-rules-target").await;
    versioned_bucket(&source, "docs", false).await;
    versioned_bucket(&source, "vault", true).await;
    versioned_bucket(&target, "copy", false).await;
    versioned_bucket(&target, "vaultcopy", true).await;
    // a versioned bucket without a replication config has nothing to check
    let without_config = source.get("/api/v1/buckets/docs/replication/check").await;
    assert_eq!(without_config.status, 404, "{}", without_config.text());
    // the role is the target the config is validated against; the rule has a target of its own
    let docs_arn = set_target(&source, target.address(), ("docs", "copy")).await;
    set_config(&source, "docs", config_xml(&docs_arn, "arn:minio:replication::stale:copy", "Enabled")).await;
    let stale = source.get("/api/v1/buckets/docs/replication/check").await;
    assert_eq!(stale.status, 404, "{}", stale.text());
    assert!(stale.text().contains("has a stale target"), "{}", stale.text());
    let locked_arn = set_target(&source, target.address(), ("vault", "vaultcopy")).await;
    let open_target = TestServer::start_listening("repl-check-rules-open").await;
    versioned_bucket(&open_target, "copy", false).await;
    let open_arn = set_target(&source, open_target.address(), ("vault", "copy")).await;
    set_config(&source, "vault", config_xml(&locked_arn, &open_arn, "Enabled")).await;
    let without_lock = source.get("/api/v1/buckets/vault/replication/check").await;
    assert_eq!(without_lock.status, 400, "{}", without_lock.text());
    assert!(without_lock.text().contains("Object Lock configuration does not exist"), "{}", without_lock.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_on_this_server_is_refused_for_the_bucket_of_the_source_only() {
    let source = TestServer::start("repl-same-server").await;
    let target = TestServer::start_listening("repl-same-server-target").await;
    for name in ["docs", "mirror"] {
        versioned_bucket(&source, name, false).await;
        versioned_bucket(&target, name, false).await;
    }
    versioned_bucket(&target, "copy", false).await;
    let copy_arn = set_target(&source, target.address(), ("docs", "copy")).await;
    set_config(&source, "docs", config_xml(&copy_arn, &copy_arn, "Enabled")).await;
    let mirror_arn = set_target(&source, target.address(), ("mirror", "mirror")).await;
    set_config(&source, "mirror", config_xml(&mirror_arn, &mirror_arn, "Enabled")).await;
    // the source server answers on the port of the target from now on
    *source.app.cells.rt.srv_port.write() = target.address().rsplit(':').next().unwrap().to_string();
    let other_bucket = source.get("/api/v1/buckets/docs/replication/check").await;
    assert_eq!(other_bucket.status, 200, "the target is this server, with another bucket: {}", other_bucket.text());
    let same_bucket = source.get("/api/v1/buckets/mirror/replication/check").await;
    assert_eq!(same_bucket.status, 400, "{}", same_bucket.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_needs_one_enabled_target_and_names_it_when_there_are_several() {
    let server = TestServer::start("repl-reset-targets").await;
    versioned_bucket(&server, "multi", false).await;
    versioned_bucket(&server, "off", false).await;
    let (first, second) = ("arn:minio:replication::one:dest", "arn:minio:replication::two:dest");
    set_config(&server, "multi", rules_xml("", &[("Enabled", first, 1), ("Enabled", second, 2)])).await;
    set_config(&server, "off", rules_xml("", &[("Disabled", first, 1)])).await;
    let several = server.put("/api/v1/buckets/multi/replication/reset", "").await;
    assert_eq!(several.status, 400, "{}", several.text());
    assert!(several.text().contains("ARN should be specified for replication reset"), "{}", several.text());
    let disabled = server.put(&format!("/api/v1/buckets/off/replication/reset?arn={first}"), "").await;
    assert_eq!(disabled.status, 400, "{}", disabled.text());
    assert!(disabled.text().contains("missing or ineligible for replication resync"), "{}", disabled.text());
}

async fn replicating_pair(tag: &str) -> (TestServer, TestServer, String) {
    let source = TestServer::start_listening(&format!("{tag}-source")).await;
    let target = TestServer::start_listening(&format!("{tag}-target")).await;
    versioned_bucket(&source, "docs", false).await;
    versioned_bucket(&target, "copy", false).await;
    let arn = set_target(&source, target.address(), ("docs", "copy")).await;
    set_config(&source, "docs", config_xml(&arn, &arn, "Enabled")).await;
    (source, target, arn)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_is_refused_when_its_target_is_gone_and_names_the_failing_step_when_the_store_fails() {
    let (source, target, arn) = replicating_pair("repl-reset-fails").await;
    let reset = |id: &str| format!("/api/v1/buckets/docs/replication/reset?arn={arn}&reset-id={id}");
    // the store fails after the target was marked: the resync does not start
    let faulty = FaultyObjects::install(source.app);
    let mut refused = Vec::new();
    for passes in 0..6 {
        faulty.fail_after("put_object", passes);
        let reply = source.put(&reset(&format!("faulty-{passes}")), "").await;
        if reply.status == 400 && reply.text().contains("injected failure of put_object") {
            refused.push(passes);
            break;
        }
    }
    faulty.heal("put_object");
    assert!(!refused.is_empty(), "a failing store refuses the start of the resync with its error");
    // the bucket of the target was removed
    target.objects().delete_bucket(&Ctx::background(), "copy", DeleteBucketOptions::default()).await.expect("the bucket goes");
    let no_bucket = source.put(&reset("no-bucket"), "").await;
    assert_eq!(no_bucket.status, 404, "{}", no_bucket.text());
    // the target does not answer at all
    drop(target);
    let unreachable = source.put(&reset("unreachable"), "").await;
    assert_eq!(unreachable.status, 503, "{}", unreachable.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_of_a_reset_is_refused_when_the_resync_state_cannot_be_read() {
    let server = TestServer::start("repl-status-fails").await;
    versioned_bucket(&server, "docs", false).await;
    let arn = "arn:minio:replication::target-id:dest";
    set_config(&server, "docs", config_xml(arn, arn, "Enabled")).await;
    let faulty = FaultyObjects::install(server.app);
    faulty.fail("get_object_n_info");
    let status = server.get(&format!("/api/v1/buckets/docs/replication/reset-status?arn={arn}")).await;
    assert_eq!(status.status, 400, "{}", status.text());
    assert!(status.text().contains("replication resync status not available"), "{}", status.text());
}

/// The metrics of the bucket once the stats of the target are in them (a replication happened), polled until `ready` says so.
async fn metrics_when(source: &TestServer, arn: &str, ready: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let mut metrics = serde_json::Value::Null;
    for _ in 0..100 {
        metrics = source.get("/api/v1/buckets/docs/replication/metrics").await.json();
        if ready(&metrics["currStats"]["Stats"][arn]) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    metrics
}

async fn replicate_object(source: &TestServer, name: &str) {
    let upload = s3lite_s3client::ObjectUpload::new("docs", name, std::io::Cursor::new(b"report".to_vec()), 6);
    source.s3_client().put_object(&Ctx::background(), upload, Default::default()).await.expect("the object is stored through the S3 front");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metrics_of_a_target_carry_its_bandwidth_when_it_has_a_limit() {
    let (source, target, arn) = replicating_pair("repl-metrics").await;
    let before = source.get("/api/v1/buckets/docs/replication/metrics").await;
    assert_eq!(before.status, 200, "{}", before.text());
    assert!(before.json()["currStats"].get("Stats").is_none(), "nothing replicated yet: {}", before.text());
    replicate_object(&source, "first.txt").await;
    let unlimited = metrics_when(&source, &arn, |stat| !stat.is_null()).await;
    assert_eq!(unlimited["currStats"]["Stats"][&arn]["limitInBits"], 0, "a target without a limit has none in its stats: {unlimited}");
    let limited = format!(r#"{{"arn":"{arn}","sourcebucket":"docs","endpoint":"{}","credentials":{{"accessKey":"{ROOT_ACCESS_KEY}","secretKey":"{ROOT_SECRET_KEY}"}},"targetbucket":"copy","secure":false,"type":"replication","region":"us-east-1","bandwidthlimit":200000000}}"#, target.address());
    let updated = source.put("/api/v1/buckets/docs/replication-targets?update=true&bandwidth=true", limited).await;
    assert_eq!(updated.status, 200, "{}", updated.text());
    replicate_object(&source, "second.txt").await;
    let with_limit = metrics_when(&source, &arn, |stat| stat["limitInBits"] == 200_000_000).await;
    assert_eq!(with_limit["currStats"]["Stats"][&arn]["limitInBits"], 200_000_000, "{with_limit}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_calls_of_a_bucket_are_denied_to_a_user_without_the_actions() {
    use super::identity_world::{Who, send_as, start_with_users};
    let server = start_with_users("repl-denied").await;
    server.make_bucket("docs").await;
    for (method, path) in [("PUT", "reset"), ("GET", "reset-status"), ("GET", "metrics"), ("GET", "check")] {
        let reply = send_as(&server, &Who::user("bob"), method, &format!("/api/v1/buckets/docs/replication/{path}"), "").await;
        assert_eq!(reply.status, 403, "{method} {path}: {}", reply.text());
    }
}

/// A value that cannot be encoded as JSON.
struct Unencodable;

impl serde::Serialize for Unencodable {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("this value has no JSON form"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_cannot_be_encoded_is_an_internal_error() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let request = http::Request::builder().uri("/api/v1/buckets/docs/replication/metrics").body(Body::empty()).unwrap();
    let call = AdminCall::new(app, "Test", RestReq::new(request), (Ctx::background(), HashMap::new()));
    let failed = json_reply(&call, serde_json::to_vec(&Unencodable)).err().expect("the value does not encode");
    assert_eq!(failed.0.status().as_u16(), 500);
}
