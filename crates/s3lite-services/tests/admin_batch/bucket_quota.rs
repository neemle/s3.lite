//! Hard bucket quotas: the configuration a bucket stores, the usage read from the data usage the scanner wrote, and the
//! refusal of an upload that would go past the quota.
use s3lite_bucket_meta::BucketQuotaSys;
use s3lite_bucket_meta::bucket_quota::{enforce_bucket_quota_hard, new_bucket_quota_sys_over};
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{
    AppState, BUCKET_QUOTA_CONFIG_FILE, BucketConfigUpdates, BucketEncryptionQueries,
    BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries,
    BucketVersioningQueries, DATA_USAGE_OBJ_NAME_PATH, document, get_bucket_quota_size,
    parse_bucket_quota, save_config,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports, ReplicationStatsUpdates};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::data_usage_utils::{BucketUsageInfo, DataUsageInfo};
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
use s3lite_services::admin_types;
use s3lite_services::internal::cachevalue;
use s3lite_testkit::services_server::TestServer;
use std::time::Duration;

fn hard_quota(size: u64) -> String {
    serde_json::json!({"quota": size, "size": size, "quotatype": "hard"}).to_string()
}

async fn set_quota(server: &TestServer, bucket: &str, document: &str) {
    let sys = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&Ctx::background(), bucket, BUCKET_QUOTA_CONFIG_FILE, document.as_bytes().to_vec()).await.expect("quota");
}

/// The data usage the scanner leaves in the meta bucket: the size of each bucket.
async fn store_usage(server: &TestServer, sizes: &[(&str, u64)]) {
    let mut usage = DataUsageInfo::default();
    for (bucket, size) in sizes {
        usage.buckets_usage.insert(bucket.to_string(), BucketUsageInfo { size: *size, ..Default::default() });
    }
    let encoded = serde_json::to_vec(&usage).unwrap();
    save_config(&Ctx::background(), &server.objects(), DATA_USAGE_OBJ_NAME_PATH, &encoded).await.expect("usage file");
}

fn quota_system(server: &TestServer) -> BucketQuotaSys {
    let usage = cachevalue::new::<DataUsageInfo>();
    new_bucket_quota_sys_over(&server.app.buckets.bucket_metadata_sys, usage, &server.app.infra)
}

#[test]
fn a_quota_document_is_valid_when_empty_or_of_a_known_type() {
    assert!(parse_bucket_quota("b", br#"{}"#).is_ok());
    let parsed = parse_bucket_quota("b", hard_quota(100).as_bytes()).unwrap();
    assert_eq!((parsed.size, parsed.quota), (100, 100));
    assert!(parse_bucket_quota("b", b"not json").is_err());
    let fifo = parse_bucket_quota("b", br#"{"quota": 10, "quotatype": "fifo"}"#).unwrap_err();
    assert!(fifo.to_string().contains("invalid quota type 'fifo'"));
    let unknown = parse_bucket_quota("b", br#"{"quota": 10, "quotatype": "weird"}"#).unwrap_err();
    assert!(unknown.to_string().contains("Invalid quota config"));
}

#[test]
fn only_a_hard_quota_has_an_enforced_size_which_falls_back_to_the_deprecated_field() {
    assert_eq!(get_bucket_quota_size(None), 0);
    let soft = admin_types::BucketQuota { quota: 5, size: 7, ..Default::default() };
    assert_eq!(get_bucket_quota_size(Some(&soft)), 0, "a quota without the hard type is not enforced");
    let hard = admin_types::BucketQuota { quota: 5, size: 7, type_: admin_types::HARD_QUOTA, ..Default::default() };
    assert_eq!(get_bucket_quota_size(Some(&hard)), 7);
    let old = admin_types::BucketQuota { quota: 5, size: 0, type_: admin_types::HARD_QUOTA, ..Default::default() };
    assert_eq!(get_bucket_quota_size(Some(&old)), 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_a_quota_takes_any_upload() {
    let server = TestServer::start("quota-none").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    enforce_bucket_quota_hard(&server.app.buckets, &ctx, "bucket", 1 << 40).await.unwrap();
    let sys = quota_system(&server);
    assert!(sys.get_value(&ctx, "bucket").await.unwrap().map_or(true, |quota| quota.size == 0));
    sys.enforce_quota_hard(&ctx, "bucket", 1 << 40).await.unwrap();
    // the size of an upload that is not known (a negative size) is let through
    sys.enforce_quota_hard(&ctx, "bucket", -1).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_that_alone_is_over_the_quota_is_refused() {
    let server = TestServer::start("quota-single").await;
    server.make_bucket("bucket").await;
    set_quota(&server, "bucket", &hard_quota(1000)).await;
    let ctx = Ctx::background();
    let sys = quota_system(&server);
    sys.enforce_quota_hard(&ctx, "bucket", 10).await.unwrap();
    let refused = sys.enforce_quota_hard(&ctx, "bucket", 1000).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketQuotaExceeded>(&refused).is_some());
    let refused = enforce_bucket_quota_hard(&server.app.buckets, &ctx, "bucket", 5000).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketQuotaExceeded>(&refused).is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_that_together_with_the_usage_reaches_the_quota_is_refused() {
    let server = TestServer::start("quota-usage").await;
    server.make_bucket("bucket").await;
    set_quota(&server, "bucket", &hard_quota(1000)).await;
    store_usage(&server, &[("bucket", 900), ("empty", 0)]).await;
    let ctx = Ctx::background();
    let sys = quota_system(&server);
    assert_eq!(sys.get_bucket_usage_info(&ctx, "bucket").await.size, 900);
    assert_eq!(sys.get_bucket_usage_info(&ctx, "unknown").await.size, 0);
    sys.enforce_quota_hard(&ctx, "bucket", 50).await.unwrap();
    assert!(sys.enforce_quota_hard(&ctx, "bucket", 100).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_readable_usage_the_quota_is_not_enforced_against_it() {
    let server = TestServer::start("quota-no-usage").await;
    server.make_bucket("bucket").await;
    set_quota(&server, "bucket", &hard_quota(1000)).await;
    let ctx = Ctx::background();

    // no object layer yet: the load fails and the usage is empty
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let usage = cachevalue::new::<DataUsageInfo>();
    let sys = new_bucket_quota_sys_over(&server.app.buckets.bucket_metadata_sys, usage, &bare.infra);
    assert_eq!(sys.get_bucket_usage_info(&ctx, "bucket").await.size, 0);
    sys.enforce_quota_hard(&ctx, "bucket", 10).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_load_that_takes_too_long_counts_as_no_usage() {
    let server = TestServer::start("quota-slow").await;
    server.make_bucket("bucket").await;
    // a usage document big enough that no read of it finishes within the deadline
    let fillers: Vec<String> = (0..3_000).map(|number| format!("filler-{number}")).collect();
    let mut sizes: Vec<(&str, u64)> = fillers.iter().map(|name| (name.as_str(), 1)).collect();
    sizes.push(("bucket", 900));
    store_usage(&server, &sizes).await;

    let ctx = Ctx::background();
    let usage = cachevalue::new::<DataUsageInfo>();
    let patient = BucketQuotaSys { usage_deadline: Duration::from_secs(60), ..new_bucket_quota_sys_over(&server.app.buckets.bucket_metadata_sys, usage, &server.app.infra) };
    assert_eq!(patient.get_bucket_usage_info(&ctx, "bucket").await.size, 900);

    let usage = cachevalue::new::<DataUsageInfo>();
    let impatient = BucketQuotaSys { usage_deadline: Duration::ZERO, ..new_bucket_quota_sys_over(&server.app.buckets.bucket_metadata_sys, usage, &server.app.infra) };
    assert_eq!(impatient.get_bucket_usage_info(&ctx, "bucket").await.size, 0);
}
