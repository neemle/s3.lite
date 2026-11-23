//! The export of bucket metadata with every config of a bucket set, with a suspended versioning, and with the storage failing
//! under each read of the configs.
use super::bucket_metadata_edges::{S3_NS, accepted, archive};
use super::faulty_objects::FaultyObjects;
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::admin_bucket_handlers::ExportedConfig;
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::set;
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, BUCKET_LIFECYCLE_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_VERSIONING_CONFIG, BucketConfigUpdates, BucketMetadataRegistry, HealingTrackerPersist,
    OBJECT_LOCK_CONFIG, PoolDecommissionControl, ReplicationStatsUpdates, SrDepsPorts,
    TierConfigEditing, ZipIn, cors, document, target,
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

const CORS: &str = r#"<CORSConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"#;

fn target_json(endpoint: &str) -> String {
    format!(
        r#"{{"sourcebucket":"docs","endpoint":"{endpoint}","credentials":{{"accessKey":"{ROOT_ACCESS_KEY}","secretKey":"{ROOT_SECRET_KEY}"}},"targetbucket":"copy","secure":false,"type":"replication","region":"us-east-1","bandwidth":0}}"#
    )
}

fn replication_xml(arn: &str) -> String {
    format!(
        r#"<ReplicationConfiguration xmlns="{S3_NS}"><Role>{arn}</Role><Rule><ID>r1</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination></Rule></ReplicationConfiguration>"#
    )
}

fn configs(arn: &str) -> Vec<(&'static str, String)> {
    vec![
        (BUCKET_POLICY_CONFIG, r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::docs/*"]}]}"#.to_string()),
        (BUCKET_LIFECYCLE_CONFIG, format!(r#"<LifecycleConfiguration xmlns="{S3_NS}"><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#)),
        (BUCKET_SSE_CONFIG, format!(r#"<ServerSideEncryptionConfiguration xmlns="{S3_NS}"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#)),
        (BUCKET_TAGGING_CONFIG, format!(r#"<Tagging xmlns="{S3_NS}"><TagSet><Tag><Key>team</Key><Value>storage</Value></Tag></TagSet></Tagging>"#)),
        (BUCKET_QUOTA_CONFIG_FILE, r#"{"quota":1048576,"quotatype":"hard"}"#.to_string()),
        (OBJECT_LOCK_CONFIG, format!(r#"<ObjectLockConfiguration xmlns="{S3_NS}"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#)),
        (BUCKET_VERSIONING_CONFIG, format!(r#"<VersioningConfiguration xmlns="{S3_NS}"><Status>Enabled</Status></VersioningConfiguration>"#)),
        (BUCKET_REPLICATION_CONFIG, replication_xml(arn)),
    ]
}

fn entry(archive: &[u8], name: &str) -> String {
    let mut zip = ZipIn::new(archive.to_vec()).expect("a zip");
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zip.open(name).unwrap_or_else(|error| panic!("{name}: {error}")), &mut text).unwrap();
    text
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_with_every_config_exports_all_of_them_and_a_suspended_versioning_too() {
    let source = TestServer::start_listening("export-all-source").await;
    let target = TestServer::start_listening("export-all-target").await;
    let ctx = Ctx::background();
    source.objects().make_bucket(&ctx, "docs", MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }).await.expect("bucket");
    target.objects().make_bucket(&ctx, "copy", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.expect("bucket");
    let set = source.put("/api/v1/buckets/docs/replication-targets", target_json(target.address())).await;
    assert_eq!(set.status, 200, "{}", set.text());
    let arn = set.json()["arn"].as_str().unwrap().to_string();
    for (file, document) in configs(&arn) {
        let updated = source.app.buckets.bucket_metadata_sys.update(&ctx, "docs", file, document.into_bytes()).await;
        assert!(updated.is_ok(), "{file}: {:?}", updated.err());
    }
    let cors = source.put("/api/v1/bucket-metadata", archive(&[("docs/cors.xml", CORS.to_string())])).await;
    assert_eq!(cors.status, 200, "{}", cors.text());
    accepted(&cors, "docs", "cors");
    let exported = source.get("/api/v1/bucket-metadata?bucket=docs").await;
    assert_eq!(exported.status, 200, "{}", exported.text());
    let mut names = ZipIn::new(exported.body.to_vec()).unwrap().names();
    names.sort();
    let mut wanted: Vec<String> = ExportedConfig::ALL.iter().map(|config| format!("docs/{}", config.file())).collect();
    wanted.sort();
    assert_eq!(names, wanted);
    assert_eq!(entry(&exported.body, &format!("docs/{BUCKET_CORS_CONFIG}")), CORS, "the CORS document is exported as it was PUT");
    assert!(entry(&exported.body, &format!("docs/{BUCKET_REPLICATION_CONFIG}")).contains(&arn));
    assert!(entry(&exported.body, &format!("docs/{BUCKET_TARGETS_FILE}")).contains(&arn));

    source.objects().make_bucket(&ctx, "paused", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.expect("bucket");
    let suspended = format!(r#"<VersioningConfiguration xmlns="{S3_NS}"><Status>Suspended</Status></VersioningConfiguration>"#);
    source.app.buckets.bucket_metadata_sys.update(&ctx, "paused", BUCKET_VERSIONING_CONFIG, suspended.into_bytes()).await.expect("suspended versioning");
    let paused = source.get("/api/v1/bucket-metadata?bucket=paused").await;
    assert!(entry(&paused.body, &format!("paused/{BUCKET_VERSIONING_CONFIG}")).contains("Suspended"), "{}", paused.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_answers_an_error_for_each_storage_call_that_fails() {
    let server = TestServer::start("export-faults").await;
    server.make_bucket("plain").await;
    let objects = FaultyObjects::install(server.app);
    let drop_cache = || async { server.app.buckets.bucket_metadata_sys.remove_entries(&["plain".to_string()]) };
    let one = objects.sweep_after(drop_cache, || server.get("/api/v1/bucket-metadata?bucket=plain")).await;
    assert!(one.len() >= 2 && one.iter().all(|status| *status == 500), "{one:?}");
    let all = objects.sweep_after(drop_cache, || server.get("/api/v1/bucket-metadata")).await;
    assert!(all.len() >= 2 && all[0] == 500, "the listing of the buckets fails first: {all:?}");
    let healthy = server.get("/api/v1/bucket-metadata?bucket=plain").await;
    assert_eq!(healthy.status, 200, "{}", healthy.text());
}
