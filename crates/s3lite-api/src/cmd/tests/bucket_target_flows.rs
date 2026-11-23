//! The remote targets and the quota of a bucket where they refuse or fail: a body beyond the limit, a target that points at the
//! server itself, a pair of sites that does not take new targets, and the storage failing under the save of the targets.
use super::faulty_objects::FaultyObjects;
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_s3client::pkg::set;
use s3lite_services::cmd::{
    BucketConfigUpdates, PoolDecommissionControl, RemoteTargetAdministration,
    ReplicationStatsUpdates, target,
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

const LIMIT: usize = 1 << 20;

fn target_json(endpoint: &str, target_bucket: &str) -> String {
    format!(
        r#"{{"sourcebucket":"docs","endpoint":"{endpoint}","credentials":{{"accessKey":"{ROOT_ACCESS_KEY}","secretKey":"{ROOT_SECRET_KEY}"}},"targetbucket":"{target_bucket}","secure":false,"type":"replication","region":"us-east-1","bandwidth":0}}"#
    )
}

async fn versioned_bucket(server: &TestServer, name: &str) {
    let options = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), name, options).await.expect("bucket");
}

fn site(name: &str, server: &TestServer) -> serde_json::Value {
    serde_json::json!({"name": name, "endpoints": format!("http://{}", server.address()), "accessKey": ROOT_ACCESS_KEY, "secretKey": ROOT_SECRET_KEY})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quota_or_a_target_beyond_the_size_limit_is_refused() {
    let server = TestServer::start("target-limit").await;
    server.make_bucket("docs").await;
    let too_large = vec![b' '; LIMIT + 1];
    let quota = server.put("/api/v1/buckets/docs/quota", too_large.clone()).await;
    assert_eq!(quota.status, 400, "{}", quota.text());
    let target = server.put("/api/v1/buckets/docs/replication-targets", too_large).await;
    assert_eq!(target.status, 400, "{}", target.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_points_at_the_server_itself_must_name_another_bucket() {
    let server = TestServer::start("target-itself").await;
    versioned_bucket(&server, "docs").await;
    *server.app.cells.rt.srv_port.write() = "9000".to_string();
    let same = server.put("/api/v1/buckets/docs/replication-targets", target_json("127.0.0.1:9000", "docs")).await;
    assert_eq!(same.status, 400, "{}", same.text());
    assert!(same.text().contains("identical"), "{}", same.text());
    let other = server.put("/api/v1/buckets/docs/replication-targets", target_json("127.0.0.1:9000", "other")).await;
    assert!(!other.text().contains("identical"), "another bucket of the same server is not the source: {}", other.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_in_a_replication_pair_takes_no_new_target_and_updates_only_known_ones() {
    let first = TestServer::start_listening("target-site-first").await;
    let second = TestServer::start_listening("target-site-second").await;
    let joined = first.put("/api/v1/site-replication", serde_json::json!([site("alpha", &first), site("beta", &second)]).to_string()).await;
    assert_eq!(joined.status, 200, "{}", joined.text());
    versioned_bucket(&first, "docs").await;
    let added = first.put("/api/v1/buckets/docs/replication-targets", target_json(second.address(), "docs")).await;
    assert_eq!(added.status, 400, "{}", added.text());
    assert!(added.text().contains("cluster replication setup"), "{}", added.text());
    let unknown = target_json(second.address(), "docs").replacen("{", r#"{"arn":"arn:minio:replication::unknown:docs","#, 1);
    let updated = first.put("/api/v1/buckets/docs/replication-targets?update=true&sync=true", unknown).await;
    assert_eq!(updated.status, 404, "{}", updated.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_is_not_set_or_removed_when_the_storage_cannot_save_the_targets() {
    let source = TestServer::start_listening("target-save-source").await;
    let target = TestServer::start_listening("target-save-target").await;
    versioned_bucket(&source, "docs").await;
    versioned_bucket(&target, "copy").await;
    let faulty = FaultyObjects::install(source.app);
    let swept = faulty
        .sweep_after(
            || async {
                let listed = source.get("/api/v1/buckets/docs/replication-targets").await;
                for entry in listed.json().as_array().cloned().unwrap_or_default() {
                    let removed = source.delete(&format!("/api/v1/buckets/docs/replication-targets?arn={}", entry["arn"].as_str().unwrap())).await;
                    assert_eq!(removed.status, 200, "{}", removed.text());
                }
            },
            || source.put("/api/v1/buckets/docs/replication-targets", target_json(target.address(), "copy")),
        )
        .await;
    assert!(swept.len() > 2 && swept.contains(&500), "every storage call of setting a target fails once: {swept:?}");
    let set = source.put("/api/v1/buckets/docs/replication-targets", target_json(target.address(), "copy")).await;
    assert_eq!(set.status, 200, "{}", set.text());
    let arn = set.json()["arn"].as_str().unwrap().to_string();
    let removal = faulty
        .sweep_after(
            || async {
                let listed = source.get("/api/v1/buckets/docs/replication-targets").await;
                if listed.json().as_array().is_none_or(|entries| entries.is_empty()) {
                    let again = source.put("/api/v1/buckets/docs/replication-targets", target_json(target.address(), "copy")).await;
                    assert_eq!(again.status, 200, "{}", again.text());
                }
            },
            || async {
                let listed = source.get("/api/v1/buckets/docs/replication-targets").await.json();
                let current = listed[0]["arn"].as_str().unwrap_or(&arn).to_string();
                source.delete(&format!("/api/v1/buckets/docs/replication-targets?arn={current}")).await
            },
        )
        .await;
    assert!(removal.contains(&500), "{removal:?}");
}
