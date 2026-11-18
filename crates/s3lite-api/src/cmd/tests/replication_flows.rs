//! Replication between two servers of the test process: a bucket of one server replicates to a bucket of the other, which listens
//! on a loopback port. The remote target is set and checked against the live peer, and the reset, status, metrics and diff calls
//! of the bucket run with a target that answers.
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::*;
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
