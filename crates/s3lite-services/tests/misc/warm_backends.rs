//! The S3 and the server warm backends against a remote S3 (an in-memory one on a loopback listener): what goes to the wire
//! (destination, metadata, storage class, version ids) and how remote failures come back.
use crate::memory_s3::{FailRule, ObjectSpec};
use crate::tier_bed::{TierBed, TIER_BUCKET};
use s3lite_services::admin_types::TierConfig;
use s3lite_ports::cmd::warm_backend::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataRegistry, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, tier,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports, TierConfigEditing};
use s3lite_tier::new_warm_backend;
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
use s3lite_types::cmd::{BackendDown, BucketNotFound, ObjectNotFound, PrefixAccessDenied};
use std::collections::HashMap;
use tokio::io::AsyncReadExt;

async fn backend(bed: &TierBed, tier: TierConfig) -> Box<dyn WarmBackend> {
    new_warm_backend(&bed.server.app.repl, tier, false).await.expect("backend")
}

fn body(data: &[u8]) -> Box<dyn tokio::io::AsyncRead + Unpin + Send> {
    Box::new(std::io::Cursor::new(data.to_vec()))
}

async fn read_all(mut reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>) -> Vec<u8> {
    let mut data = Vec::new();
    reader.read_to_end(&mut data).await.expect("read");
    data
}

fn whole() -> WarmBackendGetOpts {
    WarmBackendGetOpts::default()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_goes_below_the_prefix_with_its_metadata_and_comes_back() {
    let bed = TierBed::start("warm-s3-roundtrip").await;
    let mut tier = bed.s3_tier("COLD");
    tier.s3.as_mut().unwrap().prefix = "tier/".to_string();
    tier.s3.as_mut().unwrap().storage_class = "STANDARD_IA".to_string();
    let backend = backend(&bed, tier).await;
    let metadata = HashMap::from([("x-amz-meta-origin".to_string(), "bucket/object".to_string())]);
    let version = backend.put_with_meta("a-b-c", body(b"payload"), 7, metadata).await.unwrap();
    assert!(!version.0.is_empty(), "the bucket of the remote is versioned");
    let stored = bed.remote.latest(TIER_BUCKET, "tier/a-b-c").expect("stored below the prefix");
    assert_eq!(stored.data(), b"payload");
    assert!(stored.headers.iter().any(|(name, value)| name.to_lowercase() == "x-amz-meta-origin" && value == "bucket/object"), "{:?}", stored.headers);
    let request = bed.remote.requests_of("PUT", "tier/a-b-c").pop().unwrap();
    assert_eq!(request.header("x-amz-storage-class"), Some("STANDARD_IA"));
    assert_eq!(read_all(backend.get_value("a-b-c", version.clone(), whole()).await.unwrap()).await, b"payload");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_is_the_whole_object_or_a_range_of_a_version() {
    let bed = TierBed::start("warm-s3-ranges").await;
    let backend = backend(&bed, bed.s3_tier("COLD")).await;
    let first = backend.put("o", body(b"0123456789"), 10).await.unwrap();
    backend.put("o", body(b"abcdefghij"), 10).await.unwrap();
    assert_eq!(read_all(backend.get_value("o", RemoteVersionID::default(), whole()).await.unwrap()).await, b"abcdefghij");
    assert_eq!(read_all(backend.get_value("o", first.clone(), whole()).await.unwrap()).await, b"0123456789", "a read names its version");
    let range = WarmBackendGetOpts { start_offset: 2, length: 3 };
    assert_eq!(read_all(backend.get_value("o", first, range).await.unwrap()).await, b"234");
    let request = bed.remote.requests_of("GET", "tier/o").pop().unwrap();
    assert_eq!(request.header("range"), Some("bytes=2-4"));
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_version_leaves_the_others_and_removing_without_one_hides_the_object() {
    let bed = TierBed::start("warm-s3-remove").await;
    let backend = backend(&bed, bed.s3_tier("COLD")).await;
    let first = backend.put("o", body(b"one"), 3).await.unwrap();
    let second = backend.put("o", body(b"two"), 3).await.unwrap();
    backend.remove_entries("o", first.clone()).await.unwrap();
    let versions: Vec<String> = bed.remote.versions(TIER_BUCKET, "tier/o").into_iter().map(|version| version.version_id).collect();
    assert_eq!(versions, vec![second.0.clone()]);
    backend.remove_entries("o", RemoteVersionID::default()).await.unwrap();
    assert!(bed.remote.latest(TIER_BUCKET, "tier/o").unwrap().delete_marker);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_is_in_use_while_something_lives_below_its_prefix() {
    let bed = TierBed::start("warm-s3-in-use").await;
    let backend = backend(&bed, bed.s3_tier("COLD")).await;
    assert!(!backend.in_use().await.unwrap());
    bed.remote.put(TIER_BUCKET, "elsewhere", ObjectSpec::new(b"x"));
    assert!(!backend.in_use().await.unwrap(), "objects outside the prefix do not count");
    backend.put("o", body(b"x"), 1).await.unwrap();
    assert!(backend.in_use().await.unwrap());
    let mut at_root = bed.s3_tier("ROOT");
    at_root.s3.as_mut().unwrap().prefix = String::new();
    assert!(self::backend(&bed, at_root).await.in_use().await.unwrap(), "a tier without prefix owns the bucket");
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_failures_come_back_as_object_layer_errors() {
    let bed = TierBed::start("warm-s3-errors").await;
    let backend = backend(&bed, bed.s3_tier("COLD")).await;
    let missing = backend.get_value("nope", RemoteVersionID::default(), whole()).await.err().expect("a missing object");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&missing).is_some(), "{missing:#}");
    bed.remote.fail(FailRule::new("PUT", "tier/denied", 403, "AccessDenied"));
    let denied = backend.put("denied", body(b"x"), 1).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&denied).is_some(), "{denied:#}");
    bed.remote.fail(FailRule::new("DELETE", "tier/denied", 403, "AccessDenied"));
    let denied_remove = backend.remove_entries("denied", RemoteVersionID::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&denied_remove).is_some(), "{denied_remove:#}");
    bed.remote.fail(FailRule::new("GET", &format!("/{TIER_BUCKET}"), 404, "NoSuchBucket").with_query("list-type"));
    let listing = backend.in_use().await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&listing).is_some(), "{listing:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_that_is_down_is_a_backend_down_error() {
    let bed = TierBed::start("warm-s3-down").await;
    let mut tier = bed.s3_tier("COLD");
    tier.s3.as_mut().unwrap().endpoint = "http://127.0.0.1:1".to_string();
    let backend = backend(&bed, tier).await;
    let error = backend.put("o", body(b"x"), 1).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BackendDown>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_tier_uploads_with_the_part_size_of_the_object() {
    let bed = TierBed::start("warm-srv").await;
    let backend = backend(&bed, bed.srv_tier("WARM")).await;
    let version = backend.put_with_meta("o", body(b"payload"), 7, HashMap::from([("x-amz-meta-k".to_string(), "v".to_string())])).await.unwrap();
    assert!(!version.0.is_empty());
    assert_eq!(bed.remote.latest(TIER_BUCKET, "tier/o").unwrap().data(), b"payload");
    assert_eq!(read_all(backend.get_value("o", version.clone(), WarmBackendGetOpts { start_offset: 3, length: 4 }).await.unwrap()).await, b"load");
    assert!(backend.in_use().await.unwrap());
    backend.remove_entries("o", version).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_tier_refuses_an_object_beyond_the_largest_upload() {
    let bed = TierBed::start("warm-srv-large").await;
    let backend = backend(&bed, bed.srv_tier("WARM")).await;
    let error = backend.put("o", body(b"x"), 6 * (1 << 40)).await.unwrap_err();
    assert!(error.to_string().contains("entity too large"), "{error:#}");
    assert!(bed.remote.requests().is_empty(), "nothing was sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_tier_reports_remote_failures_like_the_s3_tier() {
    let bed = TierBed::start("warm-srv-errors").await;
    let backend = backend(&bed, bed.srv_tier("WARM")).await;
    bed.remote.fail(FailRule::new("PUT", "tier/denied", 403, "AccessDenied"));
    let denied = backend.put("denied", body(b"x"), 1).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&denied).is_some(), "{denied:#}");
}
