//! The import of bucket metadata under a failing storage, from an archive that is damaged, from a connection that breaks, and
//! the hooks of the configs it changes.
use super::bucket_metadata_edges::{S3_NS, accepted, archive, import, lock_xml, refused, status, versioning_xml};
use super::faulty_objects::FaultyObjects;
use super::server::TestServer;
use crate::admin_types;
use anyhow::anyhow;
use async_trait::async_trait;
use crate::cmd::bucket;
use crate::cmd::peer_rest_server::reply;
use crate::cmd::rest_kit::trace::named;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AuthPorts, BucketMetadataRegistry, BucketReplicationSources, DataUsageCacheIO, EncryptionError,
    IamStoreSlots, KmsAccess, ObjectDeleter, PoolDecommissionControl, SrDepsPorts,
    TierConfigEditing, buckets, cors, document, notification, service,
};
use s3lite_sysio::disk;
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
use crate::internal::kms;
use axum::body::Body;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const QUOTA: &str = r#"{"quota":1048576,"quotatype":"hard"}"#;

fn policy(bucket: &str) -> String {
    format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":{{"AWS":["*"]}},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::{bucket}/*"]}}]}}"#)
}

fn sse(key: &str) -> String {
    format!(r#"<ServerSideEncryptionConfiguration xmlns="{S3_NS}"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>{key}</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#)
}

fn use_builtin_kms(server: &TestServer) {
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS")));
}

/// A KMS that has the keys `default-key`, no key `missing`, and fails for the key `broken`.
struct Kes;

#[async_trait::async_trait]
impl kms::Conn for Kes {
    async fn version(&self) -> anyhow::Result<String> {
        Ok("kes-test".to_string())
    }

    async fn ap_is(&self) -> anyhow::Result<Vec<admin_types::KMSAPI>> {
        Ok(Vec::new())
    }

    async fn status(&self) -> anyhow::Result<HashMap<String, admin_types::ItemState>> {
        Ok(HashMap::new())
    }

    async fn create_key(&self, _request: &kms::CreateKeyRequest) -> anyhow::Result<()> {
        Ok(())
    }

    async fn list_keys(&self, _request: &kms::ListRequest) -> anyhow::Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        Ok((Vec::new(), String::new()))
    }

    async fn generate_key(&self, request: &kms::GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        match request.name.as_str() {
            "missing" => Err(kms::ERR_KEY_NOT_FOUND.into()),
            "broken" => Err(anyhow::anyhow!("the KMS is down")),
            name => Ok(kms::DEK { key_id: name.to_string(), version: 0, plaintext: vec![1; 32], ciphertext: vec![2; 32] }),
        }
    }

    async fn decrypt(&self, _request: &kms::DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Ok(Vec::new())
    }

    async fn mac(&self, _request: &kms::MACRequest) -> anyhow::Result<Vec<u8>> {
        Ok(Vec::new())
    }
}

/// The archive of one round: three new buckets, one with object lock and versioning, one with versioning, one with every other config.
fn round_archive(round: usize) -> Vec<u8> {
    let lifecycle = format!(r#"<LifecycleConfiguration xmlns="{S3_NS}"><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#);
    let tagging = format!(r#"<Tagging xmlns="{S3_NS}"><TagSet><Tag><Key>team</Key><Value>storage</Value></Tag></TagSet></Tagging>"#);
    let notification = format!(r#"<NotificationConfiguration xmlns="{S3_NS}"></NotificationConfiguration>"#);
    let cors = format!(r#"<CORSConfiguration xmlns="{S3_NS}"><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"#);
    let (locked, versioned, other) = (format!("lock{round}"), format!("ver{round}"), format!("other{round}"));
    let entries = [
        (format!("{locked}/object-lock.xml"), lock_xml("Enabled")),
        (format!("{locked}/versioning.xml"), versioning_xml("Enabled")),
        (format!("{versioned}/versioning.xml"), versioning_xml("Enabled")),
        (format!("{other}/policy.json"), policy(&other)),
        (format!("{other}/quota.json"), QUOTA.to_string()),
        (format!("{other}/tagging.xml"), tagging),
        (format!("{other}/bucket-encryption.xml"), sse("default-key")),
        (format!("{other}/lifecycle.xml"), lifecycle),
        (format!("{other}/notification.xml"), notification),
        (format!("{other}/cors.xml"), cors),
    ];
    let named: Vec<(&str, String)> = entries.iter().map(|(name, document)| (name.as_str(), document.clone())).collect();
    archive(&named)
}

/// The archive with the signature of every local header of its entries spoiled: the directory still lists the entries,
/// none of them opens.
fn with_unreadable_entries(mut bytes: Vec<u8>) -> Vec<u8> {
    let mut from = 0;
    while let Some(offset) = bytes[from..].windows(4).position(|window| window == b"PK\x03\x04") {
        bytes[from + offset + 3] = 0x09;
        from += offset + 4;
    }
    bytes
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_reports_instead_of_failing_when_a_storage_call_fails() {
    let server = TestServer::start("meta-import-sweep").await;
    use_builtin_kms(&server);
    let objects = FaultyObjects::install(server.app);
    let round = AtomicUsize::new(0);
    let statuses = objects.sweep(|| server.put("/api/v1/bucket-metadata", round_archive(round.fetch_add(1, Ordering::SeqCst)))).await;
    assert!(statuses.len() > 20, "the import makes many storage calls: {}", statuses.len());
    assert!(statuses.iter().all(|status| *status == 200), "a failing call is a line of the report: {statuses:?}");
    let last = round.load(Ordering::SeqCst);
    let clean = server.put("/api/v1/bucket-metadata", round_archive(last)).await;
    accepted(&clean, &format!("other{last}"), "policy");
    accepted(&clean, &format!("lock{last}"), "olock");
}

#[tokio::test(flavor = "multi_thread")]
async fn entries_that_cannot_be_opened_are_reported_and_nothing_of_them_is_imported() {
    let server = TestServer::start("meta-import-unreadable").await;
    let damaged = with_unreadable_entries(archive(&[("lockb/object-lock.xml", lock_xml("Enabled")), ("verb/versioning.xml", versioning_xml("Enabled")), ("otherb/policy.json", policy("otherb"))]));
    let reply = server.put("/api/v1/bucket-metadata", damaged).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    refused(&reply, "lockb", "olock");
    refused(&reply, "verb", "versioning");
    let buckets = reply.json()["buckets"].clone();
    assert!(buckets["otherb/policy.json"]["error"].as_str().is_some_and(|error| !error.is_empty()), "the entry is reported under its own name: {buckets}");
    assert_eq!(status(&reply, "otherb", "policy"), (false, String::new()), "{buckets}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_breaks_while_the_archive_is_sent_is_a_bad_request() {
    let server = TestServer::start("meta-import-broken").await;
    let body = Body::from_stream(futures::stream::iter([Err::<bytes::Bytes, std::io::Error>(std::io::Error::other("connection reset"))]));
    let reply = server.send_with_body(server.call("PUT", "/api/v1/bucket-metadata"), body).await;
    assert_eq!(reply.status, 400, "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_versioning_that_excludes_prefixes_is_taken_where_nothing_relies_on_it() {
    let server = TestServer::start("meta-import-excluded").await;
    let excluded = format!(r#"<VersioningConfiguration xmlns="{S3_NS}"><Status>Enabled</Status><ExcludedPrefixes><Prefix>logs/</Prefix></ExcludedPrefixes></VersioningConfiguration>"#);
    let report = import(&server, &[("logs/versioning.xml", excluded)]).await;
    accepted(&report, "logs", "versioning");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_policy_and_the_quota_of_an_import_are_each_told_to_the_peers_when_they_change() {
    let server = TestServer::start("meta-import-hooks").await;
    let both = import(&server, &[("both/policy.json", policy("both")), ("both/quota.json", QUOTA.to_string())]).await;
    accepted(&both, "both", "policy");
    accepted(&both, "both", "quota");
    let policy_only = import(&server, &[("alone/policy.json", policy("alone"))]).await;
    accepted(&policy_only, "alone", "policy");
    let cleared = import(&server, &[("alone/policy.json", r#"{"Version":"2012-10-17","Statement":[]}"#.to_string())]).await;
    assert_eq!(status(&cleared, "alone", "policy").0, true, "{}", cleared.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encryption_config_names_a_key_the_kms_has_or_the_import_says_why_not() {
    let server = TestServer::start("meta-import-kms").await;
    let mut service = *kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS");
    service.conn = Box::new(Kes);
    *server.app.cells.cfg.kms.write() = Some(Arc::new(service));
    let missing = import(&server, &[("keys/bucket-encryption.xml", sse("missing"))]).await;
    assert_eq!(refused(&missing, "keys", "sse"), EncryptionError::KMSKeyNotFound.to_string(), "{}", missing.text());
    let broken = import(&server, &[("keys/bucket-encryption.xml", sse("broken"))]).await;
    assert!(refused(&broken, "keys", "sse").contains("the KMS is down"), "{}", broken.text());
    let known = import(&server, &[("keys/bucket-encryption.xml", sse("default-key"))]).await;
    accepted(&known, "keys", "sse");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_into_buckets_that_are_not_resident_reports_each_storage_call_that_fails() {
    let server = TestServer::start("meta-import-cold").await;
    let objects = FaultyObjects::install(server.app);
    let lifecycle = format!(r#"<LifecycleConfiguration xmlns="{S3_NS}"><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#);
    let round = AtomicUsize::new(0);
    let make_cold_bucket = || async {
        let bucket = format!("cold{}", round.fetch_add(1, Ordering::SeqCst));
        server.make_bucket(&bucket).await;
        server.app.buckets.bucket_metadata_sys.remove_entries(&[bucket]);
    };
    let statuses = objects
        .sweep_after(make_cold_bucket, || {
            let bucket = format!("cold{}", round.load(Ordering::SeqCst) - 1);
            let (lifecycle_name, quota_name) = (format!("{bucket}/lifecycle.xml"), format!("{bucket}/quota.json"));
            let body = archive(&[(lifecycle_name.as_str(), lifecycle.clone()), (quota_name.as_str(), QUOTA.to_string())]);
            server.put("/api/v1/bucket-metadata", body)
        })
        .await;
    assert!(statuses.len() > 5 && statuses.iter().all(|status| *status == 200), "{statuses:?}");
}

fn bucket_error(report: &super::server::Reply, bucket: &str) -> String {
    report.json()["buckets"][bucket]["error"].as_str().unwrap_or_default().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_whose_metadata_lock_cannot_be_taken_imports_nothing() {
    let server = TestServer::start("meta-import-lock-refused").await;
    server.make_bucket("busy").await;
    FaultyObjects::install(server.app).refuse_locks();
    let report = import(&server, &[("busy/quota.json", QUOTA.to_string())]).await;
    assert!(report.json()["buckets"]["busy"]["error"].as_str().is_some_and(|error| error.contains("injected failure of the lock")), "{}", report.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_whose_metadata_is_lost_under_the_lock_is_stamped_with_its_creation_time() {
    let server = TestServer::start("meta-import-lost").await;
    server.make_bucket("lost").await;
    let objects = server.objects();
    let meta = objects.sys_dirs().meta().to_string();
    // the metadata file of the bucket goes when the import asks for the lock of the metadata, as when another node deletes it
    let lose_the_file = move |_bucket: &str| {
        let objects = objects.clone();
        let meta = meta.clone();
        tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async move {
                // the file is gone already when an import has failed before it saved the metadata
                let _ = ObjectLayer::delete_object(&*objects, &s3lite_ctx::Ctx::background(), &meta, "buckets/lost/.metadata.bin", ObjectOptions::default()).await;
            })
        });
    };
    let hook: Box<dyn Fn(&str) + Send + Sync> = Box::new(lose_the_file);
    server.app.buckets.lock_bucket_metadata_acquire_hook.store(Some(Arc::new(hook)));
    let faulty = FaultyObjects::install(server.app);
    faulty.fail("get_bucket_info");
    let unknown = import(&server, &[("lost/quota.json", QUOTA.to_string())]).await;
    assert!(!bucket_error(&unknown, "lost").is_empty(), "the creation time of the bucket is unknown: {}", unknown.text());
    faulty.heal("get_bucket_info");
    let stamped = import(&server, &[("lost/quota.json", QUOTA.to_string())]).await;
    accepted(&stamped, "lost", "quota");
    server.app.buckets.lock_bucket_metadata_acquire_hook.store(None);
    let disk = server.app.buckets.bucket_metadata_sys.get_config_from_disk(&s3lite_ctx::Ctx::background(), "lost").await.expect("the metadata was written again");
    assert!(!disk.created.is_zero(), "the metadata carries the creation time of the bucket");
}
