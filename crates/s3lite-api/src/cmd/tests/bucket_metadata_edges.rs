//! The import and the export of bucket metadata where they refuse or leave something out: archives that are no zip, entries that
//! name no config, every config document that does not validate, a bucket whose metadata cannot be read, the configs a bucket
//! lacks, and the replication that stands in the way of a versioning change.
use super::faulty_objects::FaultyObjects;
use super::server::{Reply, TestServer};
use crate::cmd::{bucket, rest_kit};
use crate::cmd::peer_rest_server::reply;
use s3lite_config::internal::config;
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::set;
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, AuthPorts, BUCKET_REPLICATION_CONFIG, BucketConfigUpdates,
    HealingTrackerPersist, KmsAccess, PoolDecommissionControl, ReplicationStatsUpdates,
    SrDepsPorts, ZipIn, buckets, document,
};
use s3lite_types::cmd::EndpointsListExt;
use s3lite_types::cmd::bucket_options::BucketOptions;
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
use s3lite_time::Timestamp;

pub(super) const S3_NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";
const ARN: &str = "arn:minio:replication::target-id:dest";

pub(super) fn archive(entries: &[(&str, String)]) -> Vec<u8> {
    let mut zip = rest_kit::ZipBuf::new();
    for (name, document) in entries {
        zip.add(name, 0o600, Timestamp::now(), document.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

pub(super) async fn import(server: &TestServer, entries: &[(&str, String)]) -> Reply {
    let reply = server.put("/api/v1/bucket-metadata", archive(entries)).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply
}

/// The (set, error) pair of a config of a bucket in the report of an import.
pub(super) fn status(report: &Reply, bucket: &str, key: &str) -> (bool, String) {
    let entry = &report.json()["buckets"][bucket][key];
    (entry["isSet"].as_bool().unwrap_or(false), entry["error"].as_str().unwrap_or_default().to_string())
}

pub(super) fn refused(report: &Reply, bucket: &str, key: &str) -> String {
    let (set, error) = status(report, bucket, key);
    assert!(set && !error.is_empty(), "{key} of {bucket} is refused: {}", report.text());
    error
}

pub(super) fn accepted(report: &Reply, bucket: &str, key: &str) {
    assert_eq!(status(report, bucket, key), (true, String::new()), "{key} of {bucket} is imported: {}", report.text());
}

pub(super) fn lock_xml(state: &str) -> String {
    format!(r#"<ObjectLockConfiguration xmlns="{S3_NS}"><ObjectLockEnabled>{state}</ObjectLockEnabled></ObjectLockConfiguration>"#)
}

pub(super) fn versioning_xml(state: &str) -> String {
    format!(r#"<VersioningConfiguration xmlns="{S3_NS}"><Status>{state}</Status></VersioningConfiguration>"#)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archive_that_is_no_zip_or_names_no_config_is_refused_or_reported() {
    let server = TestServer::start("meta-import-shape").await;
    let not_zip = server.put("/api/v1/bucket-metadata", "this is not a zip archive").await;
    assert_eq!(not_zip.status, 400, "{}", not_zip.text());
    let report = import(&server, &[("orphan.json", "{}".to_string()), ("a/b/c.json", "{}".to_string()), ("imp/unknown.json", "{}".to_string())]).await;
    let buckets = report.json()["buckets"].clone();
    assert!(buckets["orphan.json"]["error"].as_str().unwrap().contains("malformed zip - expecting format bucket/<config.json>"), "{report:?}", report = report.text());
    assert!(buckets["a/b/c.json"]["error"].as_str().unwrap().contains("malformed zip"), "{buckets}");
    assert!(server.objects().get_bucket_info(&Ctx::background(), "imp", BucketOptions::default()).await.is_ok(), "an entry of an unknown config still makes its bucket");
    assert_eq!(status(&report, "imp", "policy"), (false, String::new()), "nothing of the unknown file is imported: {}", report.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_object_lock_and_versioning_documents_are_checked_before_they_are_taken() {
    let server = TestServer::start("meta-import-lock").await;
    let report = import(
        &server,
        &[
            ("lockbad/object-lock.xml", "<not-closed".to_string()),
            ("verbad/versioning.xml", "<not-closed".to_string()),
            ("locked/object-lock.xml", lock_xml("Enabled")),
            ("locked/versioning.xml", versioning_xml("Suspended")),
            ("plain/versioning.xml", versioning_xml("Suspended")),
            ("replicated/versioning.xml", versioning_xml("Suspended")),
        ],
    )
    .await;
    assert!(refused(&report, "lockbad", "olock").contains("XML you provided"), "{}", report.text());
    assert!(!refused(&report, "verbad", "versioning").is_empty());
    accepted(&report, "locked", "olock");
    assert!(refused(&report, "locked", "versioning").contains("Object Lock configuration is present"), "{}", report.text());
    accepted(&report, "plain", "versioning");
    let _ = (ARN, &server);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replication_config_keeps_versioning_from_being_suspended() {
    let server = TestServer::start("meta-import-replicated").await;
    let options = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), "replicated", options).await.expect("bucket");
    let config = format!(
        r#"<ReplicationConfiguration xmlns="{S3_NS}"><Role>{ARN}</Role><Rule><ID>r1</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{ARN}</Bucket></Destination></Rule></ReplicationConfiguration>"#
    );
    server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), "replicated", BUCKET_REPLICATION_CONFIG, config.into_bytes()).await.expect("the replication config");
    let report = import(&server, &[("replicated/versioning.xml", versioning_xml("Suspended"))]).await;
    assert!(refused(&report, "replicated", "versioning").contains("replication configuration is present"), "{}", report.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_document_that_does_not_validate_is_reported_for_its_bucket() {
    let server = TestServer::start("meta-import-documents").await;
    let policy_too_large = format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":{{"AWS":["*"]}},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::docs/{}"]}}]}}"#, "x".repeat(21 * 1024));
    let cors_too_large = format!(r#"<CORSConfiguration xmlns="{S3_NS}"><CORSRule><AllowedOrigin>{}</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"#, "o".repeat(65 * 1024));
    let report = import(
        &server,
        &[
            ("docs/notification.xml", "<not-closed".to_string()),
            ("docs/policy.json", "not json".to_string()),
            ("docs/lifecycle.xml", "<not-closed".to_string()),
            ("docs/bucket-encryption.xml", "<not-closed".to_string()),
            ("docs/tagging.xml", "<not-closed".to_string()),
            ("docs/quota.json", "not json".to_string()),
            ("docs/cors.xml", "<not-closed".to_string()),
            ("big/policy.json", policy_too_large),
            ("big/cors.xml", cors_too_large),
            ("noversion/policy.json", r#"{"Statement":[]}"#.to_string()),
        ],
    )
    .await;
    for key in ["notification", "policy", "lifecycle", "sse", "tagging", "quota", "cors"] {
        assert!(!refused(&report, "docs", key).is_empty());
    }
    assert_eq!(refused(&report, "big", "policy"), "PolicyTooLarge", "{}", report.text());
    assert_eq!(refused(&report, "big", "cors"), "EntityTooLarge", "{}", report.text());
    refused(&report, "noversion", "policy");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lifecycle_and_an_encryption_config_need_the_tier_and_the_key_they_name() {
    let server = TestServer::start("meta-import-references").await;
    let transition = format!(r#"<LifecycleConfiguration xmlns="{S3_NS}"><Rule><ID>t</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Transition><Days>1</Days><StorageClass>NOSUCHTIER</StorageClass></Transition></Rule></LifecycleConfiguration>"#);
    let no_days = format!(r#"<LifecycleConfiguration xmlns="{S3_NS}"><Rule><ID>e</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration></Expiration></Rule></LifecycleConfiguration>"#);
    let key_named = |key: &str| format!(r#"<ServerSideEncryptionConfiguration xmlns="{S3_NS}"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>{key}</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#);
    let entries = [("tiers/lifecycle.xml", transition), ("tiers/lifecycle.xml", no_days.clone()), ("keys/bucket-encryption.xml", key_named("default-key"))];
    let without_kms = import(&server, &entries[2..]).await;
    assert!(refused(&without_kms, "keys", "sse").to_lowercase().contains("kms"), "{}", without_kms.text());
    let transition_report = import(&server, &entries[..1]).await;
    assert!(!refused(&transition_report, "tiers", "lifecycle").is_empty());
    let invalid = import(&server, &[("tiers/lifecycle.xml", no_days)]).await;
    assert!(!refused(&invalid, "tiers", "lifecycle").is_empty());

    *server.app.cells.cfg.kms.write() = Some(std::sync::Arc::new(*crate::internal::kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS")));
    let known = import(&server, &[("keys/bucket-encryption.xml", key_named("default-key"))]).await;
    accepted(&known, "keys", "sse");
    let unknown = import(&server, &[("keys/bucket-encryption.xml", key_named("nosuchkey"))]).await;
    assert!(!refused(&unknown, "keys", "sse").is_empty());
    let default_key = import(&server, &[("keys/bucket-encryption.xml", format!(r#"<ServerSideEncryptionConfiguration xmlns="{S3_NS}"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#))]).await;
    accepted(&default_key, "keys", "sse");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_whose_metadata_cannot_be_read_or_saved_imports_nothing() {
    let server = TestServer::start("meta-import-storage").await;
    server.make_bucket("broken").await;
    let faulty = FaultyObjects::install(server.app);
    faulty.fail("get_object_n_info");
    let report = import(&server, &[("broken/quota.json", r#"{"quota":1048576,"quotatype":"hard"}"#.to_string())]).await;
    assert!(report.json()["buckets"]["broken"]["error"].as_str().is_some_and(|error| !error.is_empty()) || status(&report, "broken", "quota").1.len() > 0, "{}", report.text());
    faulty.heal("get_object_n_info");
    faulty.fail("put_object");
    let unsaved = import(&server, &[("saved/quota.json", r#"{"quota":1048576,"quotatype":"hard"}"#.to_string())]).await;
    assert!(unsaved.json()["buckets"]["saved"]["error"].as_str().is_some_and(|error| !error.is_empty()), "{}", unsaved.text());
    faulty.heal("put_object");
    faulty.fail("make_bucket");
    let no_bucket = import(&server, &[("never/quota.json", r#"{"quota":1048576,"quotatype":"hard"}"#.to_string())]).await;
    assert!(no_bucket.json()["buckets"]["never"]["error"].as_str().is_some_and(|error| !error.is_empty()), "{}", no_bucket.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_of_a_bucket_without_configs_holds_only_what_a_bucket_always_has() {
    let server = TestServer::start("meta-export-plain").await;
    server.make_bucket("plain").await;
    let exported = server.get("/api/v1/bucket-metadata?bucket=plain").await;
    assert_eq!(exported.status, 200, "{}", exported.text());
    let names = ZipIn::new(exported.body.to_vec()).unwrap().names();
    assert!(names.iter().all(|name| name.starts_with("plain/")), "{names:?}");
    assert!(!names.contains(&format!("plain/{BUCKET_POLICY_CONFIG}")) && !names.contains(&format!("plain/{BUCKET_TAGGING_CONFIG}")), "{names:?}");
}
