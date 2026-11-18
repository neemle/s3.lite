//! The import of bucket metadata under a failing storage, from an archive that is damaged, from a connection that breaks, and
//! the hooks of the configs it changes.
use super::bucket_metadata_edges::{S3_NS, accepted, archive, import, lock_xml, refused, status, versioning_xml};
use super::faulty_objects::FaultyObjects;
use super::server::TestServer;
use crate::cmd::*;
use axum::body::Body;
use std::sync::atomic::{AtomicUsize, Ordering};

const QUOTA: &str = r#"{"quota":1048576,"quotatype":"hard"}"#;

fn policy(bucket: &str) -> String {
    format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":{{"AWS":["*"]}},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::{bucket}/*"]}}]}}"#)
}

fn sse(key: &str) -> String {
    format!(r#"<ServerSideEncryptionConfiguration xmlns="{S3_NS}"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>{key}</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#)
}

fn use_builtin_kms(server: &TestServer) {
    *server.app.cfg.kms.write() = Some(std::sync::Arc::new(*crate::internal::kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS")));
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
async fn an_encryption_config_names_a_key_the_kms_has_or_the_import_says_it_is_missing() {
    let server = TestServer::start("meta-import-kms").await;
    use_builtin_kms(&server);
    let unknown = import(&server, &[("keys/bucket-encryption.xml", sse("nosuchkey"))]).await;
    let message = refused(&unknown, "keys", "sse");
    assert_eq!(message, EncryptionError::KMSKeyNotFound.to_string(), "{}", unknown.text());
}
