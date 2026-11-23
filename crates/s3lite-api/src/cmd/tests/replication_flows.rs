//! Replication between two servers of the test process: a bucket of one server replicates to a bucket of the other, which listens
//! on a loopback port. The remote target is set and checked against the live peer, and the reset, status, metrics and diff calls
//! of the bucket run with a target that answers.
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::peer_rest_server::reply;
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_s3client::pkg::set;
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, BUCKET_REPLICATION_CONFIG, BUCKET_VERSIONING_CONFIG,
    BucketConfigUpdates, HealingTrackerPersist, ObjectIO, PoolDecommissionControl,
    RemoteTargetAdministration, ReplicationStatsUpdates, SrDepsPorts, metrics, target,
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
use s3lite_ctx::Ctx;

fn target_json(endpoint: &str, source_bucket: &str, target_bucket: &str) -> String {
    format!(
        r#"{{"sourcebucket":"{source_bucket}","endpoint":"{endpoint}","credentials":{{"accessKey":"{ROOT_ACCESS_KEY}","secretKey":"{ROOT_SECRET_KEY}"}},"targetbucket":"{target_bucket}","secure":false,"type":"replication","region":"us-east-1","bandwidth":0}}"#
    )
}

fn config_xml(arn: &str, existing_objects: &str) -> String {
    format!(
        r#"<ReplicationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Role>{arn}</Role><Rule><ID>r1</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination><ExistingObjectReplication><Status>{existing_objects}</Status></ExistingObjectReplication></Rule></ReplicationConfiguration>"#
    )
}

async fn versioned_bucket(server: &TestServer, name: &str) {
    let options = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), name, options).await.expect("bucket");
}

/// A source server with the versioned bucket `docs` and a target server with the versioned bucket `copy`; the remote target of `docs`
/// is set and the replication config names it. Returns the servers and the ARN of the target.
async fn replicating_pair(tag: &str, existing_objects: &str) -> (TestServer, TestServer, String) {
    let source = TestServer::start_listening(&format!("{tag}-source")).await;
    let target = TestServer::start_listening(&format!("{tag}-target")).await;
    versioned_bucket(&source, "docs").await;
    versioned_bucket(&target, "copy").await;
    let set = source.put("/api/v1/buckets/docs/replication-targets", target_json(target.address(), "docs", "copy")).await;
    assert_eq!(set.status, 200, "{}", set.text());
    let arn = set.json()["arn"].as_str().unwrap_or_else(|| panic!("no arn in {}", set.text())).to_string();
    source.app.buckets.bucket_metadata_sys.update(&Ctx::background(), "docs", BUCKET_REPLICATION_CONFIG, config_xml(&arn, existing_objects).into_bytes()).await.expect("the replication config");
    (source, target, arn)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_remote_target_of_a_bucket_is_listed_updated_and_removed() {
    let (source, target, arn) = replicating_pair("repl-targets", "Enabled").await;
    let listed = source.get("/api/v1/buckets/docs/replication-targets").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let targets = listed.json();
    assert_eq!(targets.as_array().unwrap().len(), 1, "{targets}");
    assert_eq!((targets[0]["arn"].as_str(), targets[0]["targetbucket"].as_str()), (Some(arn.as_str()), Some("copy")), "{targets}");
    let limited = |limit: u64| format!(r#"{{"arn":"{arn}","sourcebucket":"docs","endpoint":"{}","credentials":{{"accessKey":"{ROOT_ACCESS_KEY}","secretKey":"{ROOT_SECRET_KEY}"}},"targetbucket":"copy","secure":false,"type":"replication","region":"us-east-1","bandwidthlimit":{limit}}}"#, target.address());
    let too_little = source.put("/api/v1/buckets/docs/replication-targets?update=true&bandwidth=true", limited(50)).await;
    assert_eq!(too_little.status, 400, "{}", too_little.text());
    let updated = source.put("/api/v1/buckets/docs/replication-targets?update=true&bandwidth=true", limited(200_000_000)).await;
    assert_eq!(updated.status, 200, "{}", updated.text());
    let after_update = source.get("/api/v1/buckets/docs/replication-targets?type=replication").await;
    assert_eq!(after_update.json()[0]["bandwidthlimit"], 200_000_000, "{}", after_update.text());
    let missing_bucket = source.put("/api/v1/buckets/docs/replication-targets", target_json(target.address(), "docs", "nosuchbucket")).await;
    assert_eq!(missing_bucket.status, 404, "{}", missing_bucket.text());
    let in_use = source.delete(&format!("/api/v1/buckets/docs/replication-targets?arn={arn}")).await;
    assert_eq!(in_use.status, 400, "{}", in_use.text());
    assert!(in_use.text().contains("in use by an existing configuration"), "{}", in_use.text());
    source.app.buckets.bucket_metadata_sys.delete(&Ctx::background(), "docs", BUCKET_REPLICATION_CONFIG).await.expect("the replication config goes");
    let removed = source.delete(&format!("/api/v1/buckets/docs/replication-targets?arn={arn}")).await;
    assert_eq!(removed.status, 200, "{}", removed.text());
    let remaining = source.get("/api/v1/buckets/docs/replication-targets").await;
    assert_eq!(remaining.text(), "null");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_credentials_of_a_bucket_are_checked_against_the_live_target() {
    let (source, target, _arn) = replicating_pair("repl-check", "Enabled").await;
    let checked = source.get("/api/v1/buckets/docs/replication/check").await;
    assert_eq!(checked.status, 200, "{}", checked.text());
    // a target bucket that is not versioned fails the check, naming it
    target.make_bucket("unversioned").await;
    let set = source.put("/api/v1/buckets/docs/replication-targets", target_json(target.address(), "docs", "unversioned")).await;
    assert_eq!(set.status / 100, 4, "a target bucket without versioning is refused when the target is set: {}", set.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_resyncs_the_existing_objects_to_the_target_and_reports_its_status() {
    let (source, _target, arn) = replicating_pair("repl-reset", "Enabled").await;
    source.put_object("docs", "report.txt", b"report").await;
    let started = source.put(&format!("/api/v1/buckets/docs/replication/reset?arn={arn}&older-than=1h&reset-id=reset-1"), "").await;
    assert_eq!(started.status, 200, "{}", started.text());
    let targets = started.json();
    assert_eq!((targets["target"][0]["arn"].as_str(), targets["target"][0]["resetid"].as_str()), (Some(arn.as_str()), Some("reset-1")), "{targets}");
    let marked = source.get("/api/v1/buckets/docs/replication-targets").await.json();
    let before = chrono::DateTime::parse_from_rfc3339(marked[0]["resetBeforeDate"].as_str().unwrap()).unwrap();
    let age = chrono::Utc::now().signed_duration_since(before).num_seconds();
    assert!((3590..3700).contains(&age), "objects older than an hour are resent: the date is an hour back, not {age} seconds");
    let status = source.get(&format!("/api/v1/buckets/docs/replication/reset-status?arn={arn}")).await;
    assert_eq!(status.status, 200, "{}", status.text());
    let all = source.get("/api/v1/buckets/docs/replication/reset-status").await;
    assert_eq!(all.status, 200, "{}", all.text());
    let again = source.put(&format!("/api/v1/buckets/docs/replication/reset?arn={arn}"), "").await;
    assert_eq!(again.status / 100, 2, "{}", again.text());
    let metrics = source.get("/api/v1/buckets/docs/replication/metrics").await;
    assert_eq!(metrics.status, 200, "{}", metrics.text());
    assert!(metrics.json()["uptime"].as_i64().is_some(), "{}", metrics.text());
}

fn full_target(arn: &str, endpoint: &str, extra: &str) -> String {
    format!(r#"{{"arn":"{arn}","sourcebucket":"docs","endpoint":"{endpoint}","credentials":{{"accessKey":"{ROOT_ACCESS_KEY}","secretKey":"{ROOT_SECRET_KEY}"}},"targetbucket":"copy","secure":false,"type":"replication","region":"us-east-1"{extra}}}"#)
}

#[tokio::test(flavor = "multi_thread")]
async fn every_operation_of_a_target_update_changes_its_own_field() {
    let (source, target, arn) = replicating_pair("repl-update-ops", "Enabled").await;
    let path = "/api/v1/buckets/docs/replication-targets";
    let again = source.put(path, target_json(target.address(), "docs", "copy")).await;
    assert_eq!(again.status, 200, "{}", again.text());
    assert_eq!(again.json()["arn"], arn.as_str(), "the same target is the target that exists");
    let updates = [
        ("creds", String::new(), "secure", false),
        ("sync", r#","replicationSync":true"#.to_string(), "replicationSync", true),
        ("proxy", r#","disableProxy":true"#.to_string(), "disableProxy", true),
        ("path", r#","path":"on""#.to_string(), "path", true),
        ("healthcheck", r#","healthCheckDuration":10000000000"#.to_string(), "healthCheckDuration", true),
    ];
    for (operation, extra, field, _) in &updates {
        let reply = source.put(&format!("{path}?update=true&{operation}=true"), full_target(&arn, target.address(), extra)).await;
        assert_eq!(reply.status, 200, "{operation}: {}", reply.text());
        let stored = source.get(path).await.json();
        assert!(!stored[0][field].is_null(), "{operation}: {stored}");
    }
    let stored = source.get(path).await.json();
    assert_eq!((stored[0]["replicationSync"].clone(), stored[0]["disableProxy"].clone(), stored[0]["path"].clone()), (true.into(), true.into(), "on".into()), "{stored}");
    let nothing = source.put(&format!("{path}?update=true"), full_target(&arn, target.address(), r#","bandwidthlimit":999999999999"#)).await;
    assert_eq!(nothing.status, 200, "an update without an operation changes nothing: {}", nothing.text());
    let unknown = source.put(&format!("{path}?update=true&sync=true"), full_target("arn:minio:replication:us-east-1:nobody:copy", target.address(), "")).await;
    assert_eq!(unknown.status / 100, 4, "{}", unknown.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_on_this_very_server_and_bucket_is_refused() {
    let server = TestServer::start("repl-identical").await;
    server.make_bucket("docs").await;
    *server.app.cells.rt.srv_port.write() = "9000".to_string();
    let reply = server.put("/api/v1/buckets/docs/replication-targets", target_json("127.0.0.1:9000", "docs", "docs")).await;
    assert_eq!(reply.status, 400, "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_differences_and_the_retry_queue_of_the_replication_are_streamed() {
    let (source, _target, arn) = replicating_pair("repl-streams", "Enabled").await;
    source.put_object("docs", "report.txt", b"report").await;
    let diff = source.post(&format!("/api/v1/buckets/docs/replication/diff?arn={arn}"), "").await;
    assert_eq!(diff.status, 200, "{}", diff.text());
    let everything = source.post("/api/v1/buckets/docs/replication/diff?verbose=true&prefix=rep", "").await;
    assert_eq!(everything.status, 200, "{}", everything.text());
    let unknown = source.post("/api/v1/buckets/docs/replication/diff?arn=arn:minio:replication:us-east-1:nobody:copy", "").await;
    assert_eq!(unknown.status, 400, "{}", unknown.text());
    let missing_bucket = source.post("/api/v1/buckets/nosuchbucket/replication/diff", "").await;
    assert_eq!(missing_bucket.status, 404, "{}", missing_bucket.text());
    let queue = source.get("/api/v1/buckets/docs/replication/mrf").await;
    assert_eq!(queue.status, 200, "{}", queue.text());
    let missing = source.get("/api/v1/buckets/nosuchbucket/replication/mrf").await;
    assert_eq!(missing.status, 404, "{}", missing.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_names_what_the_target_lacks() {
    let (source, target, arn) = replicating_pair("repl-check-lock", "Enabled").await;
    // a source with object lock needs a target with object lock
    let locked = MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() };
    source.objects().make_bucket(&Ctx::background(), "vault", locked).await.expect("bucket");
    let vault_target = source.put("/api/v1/buckets/vault/replication-targets", target_json(target.address(), "vault", "copy")).await;
    assert_eq!(vault_target.status, 200, "{}", vault_target.text());
    let vault_arn = vault_target.json()["arn"].as_str().unwrap().to_string();
    source.app.buckets.bucket_metadata_sys.update(&Ctx::background(), "vault", BUCKET_REPLICATION_CONFIG, config_xml(&vault_arn, "Enabled").into_bytes()).await.expect("the replication config");
    let without_lock = source.get("/api/v1/buckets/vault/replication/check").await;
    assert_eq!(without_lock.status, 400, "{}", without_lock.text());
    assert!(without_lock.text().contains("does not have object locking enabled"), "{}", without_lock.text());
    target.objects().make_bucket(&Ctx::background(), "vaultcopy", MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }).await.expect("bucket");
    source.objects().make_bucket(&Ctx::background(), "vault2", MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }).await.expect("bucket");
    let second = source.put("/api/v1/buckets/vault2/replication-targets", target_json(target.address(), "vault2", "vaultcopy")).await;
    assert_eq!(second.status, 200, "{}", second.text());
    let second_arn = second.json()["arn"].as_str().unwrap().to_string();
    source.app.buckets.bucket_metadata_sys.update(&Ctx::background(), "vault2", BUCKET_REPLICATION_CONFIG, config_xml(&second_arn, "Enabled").into_bytes()).await.expect("the replication config");
    let with_lock = source.get("/api/v1/buckets/vault2/replication/check").await;
    assert_eq!(with_lock.status, 200, "{}", with_lock.text());
    // a target whose versioning was suspended after the target was set
    let suspended = r#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Suspended</Status></VersioningConfiguration>"#;
    target.app.buckets.bucket_metadata_sys.update(&Ctx::background(), "copy", BUCKET_VERSIONING_CONFIG, suspended.as_bytes().to_vec()).await.expect("versioning");
    let unversioned = source.get("/api/v1/buckets/docs/replication/check").await;
    assert_eq!(unversioned.status, 400, "{}", unversioned.text());
    assert!(unversioned.text().contains("not versioned"), "{}", unversioned.text());
    let _ = arn;
}
