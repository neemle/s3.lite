//! The calls of a peer that make this node reload or forget what another node changed: IAM entries, bucket metadata, the
//! metacache of a listing, the replication statistics and the pooled-setup state.
use super::peer_calls::{message, parameters, peer_of};
use super::server::TestServer;
use crate::cmd::bucket;
use crate::cmd::rest_kit::trace::named;
use s3lite_metacache::cmd::metacache::{Metacache, SCAN_STATE_SUCCESS};
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_GROUP, PEER_REST_IS_GROUP, PEER_REST_POLICY, PEER_REST_USER,
    PEER_REST_USER_OR_GROUP, PEER_REST_USER_TEMP, PEER_REST_USER_TYPE,
};
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, AuthPorts, BUCKET_NOTIFICATION_CONFIG, BUCKET_TARGETS_FILE,
    BucketConfigUpdates, BucketMetadataRegistry, HealingTrackerPersist, KmsAccess,
    PoolDecommissionControl, RemoteTargetAdministration, ReplicationStatsUpdates, SrDepsPorts,
    account, current_replication_stats,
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
use crate::internal::grid;
use s3lite_ctx::Ctx;

const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
const S3_NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_a_peer_deleted_or_changed_is_read_again_from_the_drives() {
    let server = TestServer::start("peer-iam-policy").await;
    let peer = peer_of(server.app);
    assert_eq!(server.put("/api/v1/policies/docs-read", POLICY).await.status, 200);
    let mut named = parameters(&[(PEER_REST_POLICY, "docs-read")]);
    assert!(peer.load_policy_handler(&mut named).await.1.is_none());
    assert_eq!(server.get("/api/v1/policies/docs-read").await.status, 200, "a reload keeps the stored policy");
    assert!(peer.delete_policy_handler(&mut named).await.1.is_none());
    assert_eq!(server.get("/api/v1/policies/docs-read").await.status, 200, "the drives still hold the policy, so the node keeps it");
    assert_eq!(server.delete("/api/v1/policies/docs-read").await.status, 200);
    assert!(peer.delete_policy_handler(&mut named).await.1.is_none());
    assert_eq!(server.get("/api/v1/policies/docs-read").await.status, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn users_groups_and_accounts_a_peer_changed_are_read_again_from_the_drives() {
    let server = TestServer::start("peer-iam-entries").await;
    let peer = peer_of(server.app);
    assert_eq!(server.put("/api/v1/users/alice", r#"{"secretKey":"alice-secret-123","status":"enabled"}"#).await.status, 200);
    assert_eq!(server.put("/api/v1/groups/devs/members", r#"{"members":["alice"]}"#).await.status, 200);
    let account = server.put("/api/v1/service-accounts", r#"{"targetUser":"alice","accessKey":"alicekey01","secretKey":"alice-key-secret-1"}"#).await;
    assert_eq!(account.status, 200, "{}", account.text());

    let mut user = parameters(&[(PEER_REST_USER, "alice"), (PEER_REST_USER_TEMP, "false")]);
    assert!(peer.load_user_handler(&mut user).await.1.is_none());
    let mut temporary = parameters(&[(PEER_REST_USER, "alice"), (PEER_REST_USER_TEMP, "true")]);
    assert!(peer.load_user_handler(&mut temporary).await.1.is_none());
    assert!(peer.load_group_handler(&mut parameters(&[(PEER_REST_GROUP, "devs")])).await.1.is_none());
    let mut mapping = parameters(&[(PEER_REST_USER_OR_GROUP, "devs"), (PEER_REST_USER_TYPE, "0"), (PEER_REST_IS_GROUP, "true")]);
    assert!(peer.load_policy_mapping_handler(&mut mapping).await.1.is_none());
    let mut service_account = parameters(&[(PEER_REST_USER, "alicekey01")]);
    assert!(peer.load_service_account_handler(&mut service_account).await.1.is_none());
    assert!(peer.delete_service_account_handler(&mut service_account).await.1.is_none());
    assert_eq!(server.get("/api/v1/service-accounts/alicekey01").await.status, 200, "a reload of the account keeps it");

    assert_eq!(server.delete("/api/v1/users/alice").await.status, 200);
    assert!(peer.delete_user_handler(&mut parameters(&[(PEER_REST_USER, "alice")])).await.1.is_none());
    assert_eq!(server.get("/api/v1/users/alice").await.status, 404);
}

fn empty_notification_config() -> Vec<u8> {
    format!(r#"<NotificationConfiguration xmlns="{S3_NS}"></NotificationConfiguration>"#).into_bytes()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_of_a_bucket_is_forgotten_and_read_again_on_a_peers_call() {
    let server = TestServer::start("peer-bucket-metadata").await;
    *server.app.cells.cfg.kms.write() = Some(std::sync::Arc::new(*crate::internal::kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS")));
    let peer = peer_of(server.app);
    server.make_bucket("photos").await;
    let metadata_sys = &server.app.buckets.bucket_metadata_sys;
    metadata_sys.update(&Ctx::background(), "photos", BUCKET_NOTIFICATION_CONFIG, empty_notification_config()).await.expect("the notification config");
    metadata_sys.update(&Ctx::background(), "photos", BUCKET_TARGETS_FILE, br#"{"targets":[]}"#.to_vec()).await.expect("the targets config");

    let resident = metadata_sys.count();
    let mut named = parameters(&[(PEER_REST_BUCKET, "photos")]);
    assert!(peer.delete_bucket_metadata_handler(&mut named).await.1.is_none());
    assert_eq!(metadata_sys.count(), resident - 1, "the resident metadata is dropped");
    assert!(peer.load_bucket_metadata_handler(&mut named).await.1.is_none());
    assert_eq!(metadata_sys.count(), resident, "and read again");

    let mut missing = grid::new_mss();
    assert_eq!(message(peer.delete_bucket_metadata_handler(&mut missing).await.1), "Bucket name is missing");
    assert_eq!(message(peer.load_bucket_metadata_handler(&mut missing).await.1), "Bucket name is missing");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_statistics_of_every_bucket_are_listed_with_their_proxy_counters() {
    let server = TestServer::start("peer-all-stats").await;
    let peer = peer_of(server.app);
    current_replication_stats(&server.app.repl).update_replica_stat("photos", 10);
    let (all, error) = peer.get_all_bucket_stats_handler(&mut grid::new_mss()).await;
    assert!(error.is_none());
    assert_eq!(all.stats.keys().collect::<Vec<_>>(), ["photos"]);
    assert_eq!(all.stats["photos"].replication_stats.replica_size, 10);
}

fn listing_of(bucket: &str, id: &str) -> ListPathOptions {
    ListPathOptions { id: id.to_string(), bucket: bucket.to_string(), base_dir: "dir/".to_string(), create: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_asks_for_the_metacache_of_a_listing_and_updates_it() {
    let server = TestServer::start("peer-metacache").await;
    server.make_bucket("photos").await;
    let peer = peer_of(server.app);
    let (created, error) = peer.get_metacache_listing_handler(&mut listing_of("photos", "listing-1")).await;
    assert!(error.is_none());
    assert_eq!((created.id.as_str(), created.bucket.as_str()), ("listing-1", "photos"));

    let mut update = created.clone();
    update.status = SCAN_STATE_SUCCESS;
    let (merged, error) = peer.update_metacache_listing_handler(&mut update).await;
    assert!(error.is_none());
    assert_eq!(merged.status, SCAN_STATE_SUCCESS);

    let mut unknown = Metacache { id: "never-listed".to_string(), bucket: "photos".to_string(), ..Default::default() };
    let (empty, error) = peer.update_metacache_listing_handler(&mut unknown).await;
    assert!(!message(error).is_empty(), "a listing nobody started cannot be updated");
    assert!(empty.id.is_empty());
}
