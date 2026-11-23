//! The reply headers of an object that a lifecycle rule will expire: the expiry the client may rely on.
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{BUCKET_LIFECYCLE_CONFIG, BucketConfigUpdates, HeaderEnv, ObjectIO, set_object_headers};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::env;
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
use s3lite_testkit::services_server::TestServer;

const EXPIRE_AFTER_A_DAY: &str = r#"<LifecycleConfiguration><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_under_an_expiry_rule_reports_when_it_expires() {
    let server = TestServer::start("headers-lifecycle").await;
    server.make_bucket("bucket").await;
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    metadata.update(&Ctx::background(), "bucket", BUCKET_LIFECYCLE_CONFIG, EXPIRE_AFTER_A_DAY.as_bytes().to_vec()).await.unwrap();

    let stored = server.put_object("bucket", "logs/today", b"data").await;
    let ctx = Ctx::background();
    let env = HeaderEnv { app: server.app, ctx: &ctx };
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, stored.clone(), None, ObjectOptions::default()).await.unwrap();
    let expiration = headers.get("x-amz-expiration").expect("the expiry header").to_str().unwrap().to_string();
    assert!(expiration.contains("rule-id=\"expire\""), "{expiration}");
    assert!(expiration.starts_with("expiry-date="), "{expiration}");

    // an object outside the prefix of the rule has no expiry
    let other = server.put_object("bucket", "data/today", b"data").await;
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, other, None, ObjectOptions::default()).await.unwrap();
    assert!(headers.get("x-amz-expiration").is_none());

    // a bucket without a lifecycle configuration reports none and is no error
    server.make_bucket("plain").await;
    let plain = server.put_object("plain", "logs/today", b"data").await;
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, plain, None, ObjectOptions::default()).await.unwrap();
    assert!(headers.get("x-amz-expiration").is_none());
}
