//! The replication calls of a bucket that are not S3 protocol: reset, reset status, metrics and the credentials check,
//! on a bucket whose replication config names a target that does not exist.
use super::server::TestServer;
use crate::cmd::*;
use s3lite_ctx::Ctx;

const ARN: &str = "arn:minio:replication::target-id:dest";

fn config(existing_objects: &str) -> String {
    format!(r#"<ReplicationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Role>{ARN}</Role><Rule><ID>r1</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{ARN}</Bucket></Destination><ExistingObjectReplication><Status>{existing_objects}</Status></ExistingObjectReplication></Rule></ReplicationConfiguration>"#)
}

async fn bucket_with(server: &TestServer, name: &str, existing_objects: &str) {
    let options = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), name, options).await.expect("bucket");
    server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), name, BUCKET_REPLICATION_CONFIG, config(existing_objects).into_bytes()).await.expect("the replication config");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_without_replication_config_has_nothing_to_reset_report_or_check() {
    let server = TestServer::start("repl-none").await;
    server.make_bucket("plain").await;
    let mut seen = Vec::new();
    for (method, path) in [
        ("PUT", "/api/v1/buckets/plain/replication/reset"),
        ("GET", "/api/v1/buckets/plain/replication/reset-status"),
        ("GET", "/api/v1/buckets/plain/replication/metrics"),
        ("GET", "/api/v1/buckets/plain/replication/check"),
        ("PUT", "/api/v1/buckets/nosuchbucket/replication/reset"),
        ("GET", "/api/v1/buckets/nosuchbucket/replication/reset-status"),
        ("GET", "/api/v1/buckets/nosuchbucket/replication/metrics"),
        ("GET", "/api/v1/buckets/nosuchbucket/replication/check"),
        ("PUT", "/api/v1/buckets/plain/replication/reset?older-than=nonsense"),
    ] {
        seen.push((method, path, server.send(server.call(method, path)).await.status));
    }
    let statuses: Vec<u16> = seen.iter().map(|(_, _, status)| *status).collect();
    assert_eq!(statuses, [404, 404, 404, 400, 404, 404, 404, 400, 400]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replication_config_with_a_missing_target_cannot_be_reset_or_checked() {
    let server = TestServer::start("repl-config").await;
    bucket_with(&server, "docs", "Enabled").await;
    bucket_with(&server, "never", "Disabled").await;
    let mut seen = Vec::new();
    for (method, path) in [
        ("PUT", "/api/v1/buckets/docs/replication/reset"),
        ("PUT", "/api/v1/buckets/docs/replication/reset?arn=arn:minio:replication::other:dest&older-than=24h&reset-id=id1"),
        ("PUT", "/api/v1/buckets/never/replication/reset?arn=arn:minio:replication::target-id:dest"),
        ("GET", "/api/v1/buckets/docs/replication/reset-status"),
        ("GET", "/api/v1/buckets/docs/replication/metrics"),
        ("GET", "/api/v1/buckets/docs/replication/check"),
    ] {
        let reply = server.send(server.call(method, path)).await;
        seen.push((method, path, reply.status, reply.text().chars().take(120).collect::<String>()));
    }
    let statuses: Vec<(u16, &str)> = seen.iter().map(|(_, _, status, body)| (*status, body.as_str())).collect();
    assert_eq!(statuses[0], (404, r#"{"error":"The remote target does not exist"}"#));
    assert_eq!(statuses[1], statuses[0], "a target that is not in the config is as unknown as none");
    assert_eq!(statuses[2], (400, r#"{"error":"No matching ExistingObjects rule enabled"}"#));
    assert_eq!(statuses[3], (200, "{}"));
    assert_eq!(statuses[4].0, 200);
    assert_eq!(statuses[5], statuses[0], "the credentials check of a rule needs its target");
}
