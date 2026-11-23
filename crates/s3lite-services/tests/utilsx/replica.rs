//! A replicated version that wants to replace a protected stored one on a real node: the guard reads the data of both and
//! refuses a replacement that is not a byte-for-byte retransmit, through the object layer over pools and through a bare
//! erasure set.
use anyhow::{Result, anyhow};
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_ilm::ExpiryOp;
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_service_core::cmd::{ObjectIO, pools};
use s3lite_types::cmd::ObjectInfo;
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
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::{reader_of, TestServer};
use std::collections::HashMap;
use tokio::io::AsyncReadExt;

const HOLD: &str = "x-amz-object-lock-legal-hold";
const MODE: &str = "x-amz-object-lock-mode";
const UNTIL: &str = "x-amz-object-lock-retain-until-date";
const NEW_VERSION: &str = "11111111-1111-4111-8111-111111111111";

fn user_defined(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

async fn locked_server(tag: &str) -> TestServer {
    locked_server_of_pools(tag, 1).await
}

async fn locked_server_of_pools(tag: &str, pools: usize) -> TestServer {
    let server = TestServer::start_pools(tag, pools).await;
    server.make_bucket_with("locked", MakeBucketOptions { versioning_enabled: true, lock_enabled: true, ..Default::default() }).await;
    server
}

/// The options of a write of the stored version from a peer: `reconcile` is what a trusted replica write adds to the marker.
fn replica(version_id: &str, reconcile: bool, entries: &[(&str, &str)]) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), replication_request: true, replica_lock_reconcile: reconcile, user_defined: user_defined(entries), ..Default::default() }
}

async fn body(server: &TestServer, key: &str, version_id: &str) -> Vec<u8> {
    let request = ReadRequest { rs: None, headers: ::http::HeaderMap::new() };
    let options = ObjectOptions { version_id: version_id.to_string(), ..Default::default() };
    let mut reader = ObjectLayer::get_object_n_info(&*server.objects(), &Ctx::background(), ObjectRef::new("locked", key), request, options).await.expect("object");
    let mut content = Vec::new();
    reader.reader.read_to_end(&mut content).await.expect("content");
    content
}

async fn write(server: &TestServer, key: &str, data: &[u8], options: ObjectOptions) -> Result<ObjectInfo> {
    ObjectLayer::put_object(&*server.objects(), &Ctx::background(), ObjectRef::new("locked", key), reader_of(data), options).await
}

fn is_locked(error: &anyhow::Error) -> bool {
    error.downcast_ref::<ObjectLocked>().is_some()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_under_legal_hold_keeps_its_data_against_a_replica_with_other_data() {
    let server = locked_server("utilsx-hold").await;
    let stored = server.put_object_with("locked", "held", b"original", ObjectOptions { versioned: true, user_defined: user_defined(&[(HOLD, "ON")]), ..Default::default() }).await;

    let refused = write(&server, "held", b"replaced!", replica(&stored.version_id, true, &[])).await.unwrap_err();
    assert!(is_locked(&refused), "{refused:?}");
    assert_eq!(body(&server, "held", &stored.version_id).await, b"original");
    let shorter = write(&server, "held", b"orig", replica(&stored.version_id, true, &[])).await.unwrap_err();
    assert!(is_locked(&shorter), "{shorter:?}");
    assert_eq!(body(&server, "held", &stored.version_id).await, b"original");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retransmit_of_a_protected_version_with_the_same_data_is_accepted() {
    let server = locked_server("utilsx-retransmit").await;
    let stored = server.put_object_with("locked", "held", b"original", ObjectOptions { versioned: true, user_defined: user_defined(&[(HOLD, "ON")]), ..Default::default() }).await;
    let written = write(&server, "held", b"original", replica(&stored.version_id, true, &[])).await.expect("a retransmit with the same data");
    assert_eq!(written.version_id, stored.version_id);
    assert_eq!(body(&server, "held", &stored.version_id).await, b"original");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_write_that_does_not_reconcile_the_lock_cannot_replace_a_protected_version_even_with_equal_data() {
    let server = locked_server("utilsx-marker").await;
    let stored = server.put_object_with("locked", "held", b"original", ObjectOptions { versioned: true, user_defined: user_defined(&[(HOLD, "ON")]), ..Default::default() }).await;
    let refused = write(&server, "held", b"original", replica(&stored.version_id, false, &[])).await.unwrap_err();
    assert!(is_locked(&refused), "{refused:?}");
    assert_eq!(body(&server, "held", &stored.version_id).await, b"original");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_nothing_protects_is_replaced_and_a_version_that_is_not_there_is_written() {
    let server = locked_server("utilsx-free").await;
    let stored = server.put_object_with("locked", "free", b"original", ObjectOptions { versioned: true, ..Default::default() }).await;
    write(&server, "free", b"replaced!", replica(&stored.version_id, true, &[])).await.expect("an unprotected version is replaced");
    assert_eq!(body(&server, "free", &stored.version_id).await, b"replaced!");
    // A version that does not exist yet.
    let created = write(&server, "fresh", b"new data", replica(NEW_VERSION, true, &[])).await.expect("a new version is written");
    assert_eq!(created.version_id, NEW_VERSION);
    assert_eq!(body(&server, "fresh", NEW_VERSION).await, b"new data");
    // The key exists, but not the version.
    let other = write(&server, "free", b"another", replica(NEW_VERSION, true, &[])).await.expect("another version of the key is written");
    assert_eq!(other.version_id, NEW_VERSION);
}

/// The value of a metadata entry of a stored version, whatever the case of its key.
async fn entry_of(server: &TestServer, key: &str, version_id: &str, name: &str) -> Option<String> {
    let options = ObjectOptions { version_id: version_id.to_string(), ..Default::default() };
    let info = server.objects().get_object_info(&Ctx::background(), "locked", key, options).await.expect("info");
    info.user_defined.iter().find(|(entry, _)| entry.eq_ignore_ascii_case(name)).map(|(_, value)| value.clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compliance_retention_survives_a_replica_that_carries_none_or_a_shorter_one() {
    let server = locked_server("utilsx-compliance").await;
    let lock = [(MODE, "COMPLIANCE"), (UNTIL, "2099-01-01T00:00:00Z")];
    let stored = server.put_object_with("locked", "vault", b"original", ObjectOptions { versioned: true, user_defined: user_defined(&lock), ..Default::default() }).await;
    // The write reconciles the lock of the stored version into the replica before the data is compared: the same data is
    // accepted and the retention is still there afterwards.
    write(&server, "vault", b"original", replica(&stored.version_id, true, &[])).await.expect("the same data");
    assert_eq!(entry_of(&server, "vault", &stored.version_id, MODE).await.as_deref(), Some("COMPLIANCE"));
    write(&server, "vault", b"original", replica(&stored.version_id, true, &[(MODE, "COMPLIANCE"), (UNTIL, "2098-01-01T00:00:00Z")])).await.expect("the same data");
    assert!(entry_of(&server, "vault", &stored.version_id, UNTIL).await.is_some_and(|until| until.starts_with("2099-01-01")));
    // Other data is refused whatever the retention it carries.
    let refused = write(&server, "vault", b"replaced!", replica(&stored.version_id, true, &lock)).await.unwrap_err();
    assert!(is_locked(&refused), "{refused:?}");
    assert_eq!(body(&server, "vault", &stored.version_id).await, b"original");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bare_erasure_set_guards_the_content_of_a_protected_version_by_itself() {
    let server = locked_server("utilsx-set").await;
    let stored = server.put_object_with("locked", "held", b"original", ObjectOptions { versioned: true, user_defined: user_defined(&[(HOLD, "ON")]), ..Default::default() }).await;
    let objects = server.objects();
    let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools");
    let sets = &pools.server_pools[0];
    // No guard is passed in the options: the set brings its own.
    let refused = sets.put_object(ObjectRef::new("locked", "held"), &mut reader_of(b"replaced!"), replica(&stored.version_id, true, &[])).await.unwrap_err();
    assert!(is_locked(&refused), "{refused:?}");
    let marker_only = sets.put_object(ObjectRef::new("locked", "held"), &mut reader_of(b"original"), replica(&stored.version_id, false, &[])).await.unwrap_err();
    assert!(is_locked(&marker_only), "{marker_only:?}");
    sets.put_object(ObjectRef::new("locked", "held"), &mut reader_of(b"original"), replica(&stored.version_id, true, &[])).await.expect("a retransmit with the same data");
    // A version that is not there is written.
    let created = sets.put_object(ObjectRef::new("locked", "fresh"), &mut reader_of(b"new"), replica(NEW_VERSION, true, &[])).await.expect("a new version");
    assert_eq!(created.version_id, NEW_VERSION);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_pool_of_a_deployment_is_asked_before_a_replica_replaces_a_protected_version() {
    let server = locked_server_of_pools("utilsx-pools", 2).await;
    let stored = server.put_object_with("locked", "held", b"original", ObjectOptions { versioned: true, user_defined: user_defined(&[(HOLD, "ON")]), ..Default::default() }).await;
    let refused = write(&server, "held", b"replaced!", replica(&stored.version_id, true, &[])).await.unwrap_err();
    assert!(is_locked(&refused), "{refused:?}");
    let marker_only = write(&server, "held", b"original", replica(&stored.version_id, false, &[])).await.unwrap_err();
    assert!(is_locked(&marker_only), "{marker_only:?}");
    write(&server, "held", b"original", replica(&stored.version_id, true, &[])).await.expect("a retransmit with the same data");
    assert_eq!(body(&server, "held", &stored.version_id).await, b"original");
    // A version that is in no pool is written.
    let created = write(&server, "fresh", b"new", replica(NEW_VERSION, true, &[])).await.expect("a new version");
    assert_eq!(created.version_id, NEW_VERSION);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compressed_replica_must_declare_the_size_of_the_data_it_carries() {
    let server = locked_server("utilsx-declared").await;
    let stored = server.put_object_with("locked", "held", b"original", ObjectOptions { versioned: true, user_defined: user_defined(&[(HOLD, "ON")]), ..Default::default() }).await;
    let compression = "X-S3lite-Internal-compression".to_string();
    let actual_size = "X-S3lite-Internal-actual-size".to_string();
    // A forged size: a zero size could otherwise hide a non-empty replacement.
    for declared in ["0", "5", "not a number"] {
        let forged = replica(&stored.version_id, true, &[(compression.as_str(), "scheme"), (actual_size.as_str(), declared)]);
        let refused = write(&server, "held", b"original", forged).await.unwrap_err();
        assert!(is_locked(&refused), "{declared}: {refused:?}");
    }
    assert_eq!(body(&server, "held", &stored.version_id).await, b"original");
}
