//! The bucket metadata of the admin API: a bucket with every kind of config is exported as a zip, the zip is imported into
//! another server, and the quota calls read what the import wrote.
use super::server::TestServer;
use crate::cmd::rest_kit;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, AuthPorts, BUCKET_LIFECYCLE_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, BUCKET_VERSIONING_CONFIG,
    BucketConfigUpdates, HealingTrackerPersist, KmsAccess, OBJECT_LOCK_CONFIG,
    PoolDecommissionControl, ReplicationStatsUpdates, SrDepsPorts, ZipIn, cors, document, target,
};
use s3lite_types::cmd::EndpointsListExt;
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

const BUCKET: &str = "docs";
const S3_NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

fn configs() -> Vec<(&'static str, String)> {
    vec![
        (BUCKET_POLICY_CONFIG, r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::docs/*"]}]}"#.to_string()),
        (BUCKET_LIFECYCLE_CONFIG, format!(r#"<LifecycleConfiguration xmlns="{S3_NS}"><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#)),
        (BUCKET_SSE_CONFIG, format!(r#"<ServerSideEncryptionConfiguration xmlns="{S3_NS}"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#)),
        (BUCKET_TAGGING_CONFIG, format!(r#"<Tagging xmlns="{S3_NS}"><TagSet><Tag><Key>team</Key><Value>storage</Value></Tag></TagSet></Tagging>"#)),
        (BUCKET_QUOTA_CONFIG_FILE, r#"{"quota":1048576,"quotatype":"hard"}"#.to_string()),
        (OBJECT_LOCK_CONFIG, format!(r#"<ObjectLockConfiguration xmlns="{S3_NS}"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#)),
        (BUCKET_VERSIONING_CONFIG, format!(r#"<VersioningConfiguration xmlns="{S3_NS}"><Status>Enabled</Status></VersioningConfiguration>"#)),
    ]
}

async fn locked_bucket(server: &TestServer) {
    let options = MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), BUCKET, options).await.expect("bucket");
}

async fn bucket_with_every_config(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    locked_bucket(&server).await;
    for (file, document) in configs() {
        let metadata = server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), BUCKET, file, document.into_bytes()).await;
        assert!(metadata.is_ok(), "{file}: {:?}", metadata.err());
    }
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_holds_one_file_per_config_of_the_bucket() {
    let server = bucket_with_every_config("meta-export").await;
    let exported = server.get(&format!("/api/v1/bucket-metadata?bucket={BUCKET}")).await;
    assert_eq!(exported.status, 200, "{}", exported.text());
    let zip = ZipIn::new(exported.body.to_vec()).unwrap();
    let mut names = zip.names();
    names.sort();
    let mut wanted: Vec<String> = configs().iter().map(|(file, _)| format!("{BUCKET}/{file}")).collect();
    wanted.push(format!("{BUCKET}/{BUCKET_NOTIFICATION_CONFIG}"));
    wanted.push(format!("{BUCKET}/{BUCKET_TARGETS_FILE}"));
    wanted.sort();
    assert_eq!(names, wanted);
    let mut archive = ZipIn::new(exported.body.to_vec()).unwrap();
    let mut lifecycle = String::new();
    std::io::Read::read_to_string(&mut archive.open(&format!("{BUCKET}/{BUCKET_LIFECYCLE_CONFIG}")).unwrap(), &mut lifecycle).unwrap();
    assert!(lifecycle.contains("<LifecycleConfiguration"), "the exported lifecycle is the document an import reads: {lifecycle}");
    let all = server.get("/api/v1/bucket-metadata").await;
    assert_eq!(ZipIn::new(all.body.to_vec()).unwrap().names().len(), wanted.len(), "every bucket when none is named");
    assert_eq!(server.get("/api/v1/bucket-metadata?bucket=nosuchbucket").await.status, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_exported_bucket_is_imported_into_another_server() {
    let source = bucket_with_every_config("meta-source").await;
    let archive = source.get(&format!("/api/v1/bucket-metadata?bucket={BUCKET}")).await.body.to_vec();
    let target = TestServer::start("meta-target").await;
    *target.app.cells.cfg.kms.write() = Some(std::sync::Arc::new(*crate::internal::kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS")));
    let imported = target.put("/api/v1/bucket-metadata", archive.clone()).await;
    assert_eq!(imported.status, 200, "{}", imported.text());
    let report = imported.json();
    assert!(report.is_object(), "{report}");
    let quota = target.get(&format!("/api/v1/buckets/{BUCKET}/quota")).await;
    assert_eq!(quota.status, 200, "{}", quota.text());
    assert_eq!(quota.json()["quota"], 1048576);
    let again = target.get(&format!("/api/v1/bucket-metadata?bucket={BUCKET}")).await;
    let imported_names = ZipIn::new(again.body.to_vec()).unwrap().names();
    for (file, _) in configs() {
        assert!(imported_names.contains(&format!("{BUCKET}/{file}")), "{file} is imported: {imported_names:?} {report}");
    }

    let cors = format!(r#"<CORSConfiguration xmlns="{S3_NS}"><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"#);
    let mut only_cors = rest_kit::ZipBuf::new();
    only_cors.add(&format!("{BUCKET}/{BUCKET_CORS_CONFIG}"), 0o600, s3lite_time::Timestamp::now(), cors.as_bytes()).unwrap();
    let imported = target.put("/api/v1/bucket-metadata", only_cors.finish().unwrap()).await;
    assert_eq!(imported.status, 200, "{}", imported.text());
    let exported = target.get(&format!("/api/v1/bucket-metadata?bucket={BUCKET}")).await;
    let mut zip = ZipIn::new(exported.body.to_vec()).unwrap();
    let mut stored = String::new();
    std::io::Read::read_to_string(&mut zip.open(&format!("{BUCKET}/{BUCKET_CORS_CONFIG}")).unwrap(), &mut stored).unwrap();
    assert!(stored.contains("AllowedOrigin"), "{stored}");
    assert_eq!(target.put("/api/v1/bucket-metadata", b"not a zip".to_vec()).await.status / 100, 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_quota_of_a_bucket_is_set_read_and_refused_when_unreadable() {
    let server = TestServer::start("meta-quota").await;
    server.make_bucket(BUCKET).await;
    assert_eq!(server.put(&format!("/api/v1/buckets/{BUCKET}/quota"), r#"{"quota":2048,"quotatype":"hard"}"#).await.status, 200);
    assert_eq!(server.get(&format!("/api/v1/buckets/{BUCKET}/quota")).await.json()["quota"], 2048);
    assert_eq!(server.put(&format!("/api/v1/buckets/{BUCKET}/quota"), "not json").await.status, 500, "an unreadable quota is an internal error, as in the reference");
    assert_eq!(server.put("/api/v1/buckets/nosuchbucket/quota", r#"{"quota":1,"quotatype":"hard"}"#).await.status, 404);
    assert_eq!(server.get("/api/v1/buckets/nosuchbucket/quota").await.status, 404);
    assert!(server.get("/api/v1/buckets/docs/replication-targets").await.json().is_null(), "a bucket without targets has none to list");
}
