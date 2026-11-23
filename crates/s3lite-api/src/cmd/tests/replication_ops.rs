//! The replication calls of a bucket that are not S3 protocol: reset, reset status, metrics and the credentials check,
//! on a bucket whose replication config names a target that does not exist.
use super::server::TestServer;
use crate::cmd::peer_rest_server::reply;
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, BUCKET_REPLICATION_CONFIG, BucketConfigUpdates, HealingTrackerPersist,
    PoolDecommissionControl, RemoteTargetAdministration, ReplicationStatsUpdates, SrDepsPorts,
};
use s3lite_types::cmd::endpoint;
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

fn target(endpoint: &str, bucket: &str, bandwidth: u64) -> String {
    format!(r#"{{"sourcebucket":"docs","endpoint":"{endpoint}","credentials":{{"accessKey":"access","secretKey":"secret-key-1"}},"targetbucket":"{bucket}","secure":false,"type":"replication","region":"us-east-1","bandwidth":{bandwidth}}}"#)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_target_is_checked_before_it_is_stored() {
    let server = TestServer::start("repl-targets").await;
    server.make_bucket("docs").await;
    let path = "/api/v1/buckets/docs/replication-targets";
    let mut seen = Vec::new();
    seen.push(("not json", server.put(path, "not json").await.status));
    seen.push(("too little bandwidth", server.put(path, target("127.0.0.1:1", "dest", 50)).await.status));
    seen.push(("unreachable", server.put(path, target("127.0.0.1:1", "dest", 0)).await.status));
    seen.push(("update of an unknown target", server.put(&format!("{path}?update=true"), target("127.0.0.1:1", "dest", 0)).await.status));
    seen.push(("unknown bucket", server.put("/api/v1/buckets/nosuchbucket/replication-targets", target("127.0.0.1:1", "dest", 0)).await.status));
    seen.push(("removal of an unknown target", server.delete(&format!("{path}?arn=arn:minio:replication::none:dest")).await.status));
    seen.push(("removal from an unknown bucket", server.delete("/api/v1/buckets/nosuchbucket/replication-targets?arn=a").await.status));
    seen.push(("list", server.get(path).await.status));
    seen.push(("typed list", server.get(&format!("{path}?type=replication")).await.status));
    let expected = [("not json", 400), ("too little bandwidth", 503), ("unreachable", 503), ("update of an unknown target", 400), ("unknown bucket", 404), ("removal of an unknown target", 404), ("removal from an unknown bucket", 404), ("list", 200), ("typed list", 200)];
    assert_eq!(seen, expected);
}
