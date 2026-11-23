//! The calls of a peer on a node whose state is incomplete or broken: a bucket without configs, a node that has not started, a
//! rebalance record that cannot be read, drives that are gone.
use super::peer_calls::{message, parameters, peer_of, without_object_layer};
use super::server::TestServer;
use crate::cmd::bucket;
use crate::cmd::peer_rest_server::waiting_drives_node;
use s3lite_config::internal::config::drive;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_proto::cmd::{PEER_REST_BUCKET, PEER_REST_START_REBALANCE};
use s3lite_services::cmd::{BucketMetadataRegistry, ObjectIO, SrDepsPorts};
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
use crate::internal::grid;

fn named(bucket: &str) -> grid::MSS {
    parameters(&[(PEER_REST_BUCKET, bucket)])
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_of_a_bucket_without_notifications_or_targets_is_read_again_as_it_is() {
    let server = TestServer::start("peer-plain-metadata").await;
    server.make_bucket("plain").await;
    let metadata_sys = &server.app.buckets.bucket_metadata_sys;
    let peer = peer_of(server.app);
    assert!(peer.delete_bucket_metadata_handler(&mut named("plain")).await.1.is_none());
    let resident = metadata_sys.count();
    assert!(peer.load_bucket_metadata_handler(&mut named("plain")).await.1.is_none());
    assert_eq!(metadata_sys.count(), resident + 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_of_a_bucket_is_not_read_without_the_object_layer_or_from_a_record_that_cannot_be_read() {
    assert_eq!(message(without_object_layer().load_bucket_metadata_handler(&mut named("plain")).await.1), "Server not initialized, please try again");

    let server = TestServer::start("peer-broken-metadata").await;
    server.make_bucket("broken").await;
    let meta_bucket = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta_bucket, "buckets/broken/.metadata.bin", b"not metadata").await;
    let refused = peer_of(server.app).load_bucket_metadata_handler(&mut named("broken")).await.1;
    assert!(!message(refused).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_record_that_cannot_be_read_is_logged_and_the_node_carries_on() {
    let server = TestServer::start("peer-broken-rebalance").await;
    let meta_bucket = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta_bucket, "rebalance.bin", b"not a record").await;
    let answer = peer_of(server.app).load_rebalance_meta_handler(&mut parameters(&[(PEER_REST_START_REBALANCE, "false")])).await.1;
    assert!(answer.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buckets_of_the_drives_are_not_listed_when_the_drives_are_gone() {
    let server = TestServer::start("peer-gone-drives").await;
    let peer = peer_of(server.app);
    server.make_bucket("photos").await;
    for drive in server.app.infra.drives.snapshot().into_iter().flatten() {
        std::fs::remove_dir_all(&drive.endpoint().url.path).unwrap();
    }
    let (listed, error) = peer.list_buckets_handler(&mut BucketOptions::default()).await;
    assert!(!message(error).is_empty(), "the drives hold no buckets any more");
    assert!(listed.val.is_none() || listed.val.as_ref().is_some_and(Vec::is_empty));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_fails_otherwise_than_as_faulty_is_not_reported_as_waiting() {
    let server = TestServer::start("peer-drive-down").await;
    for drive in server.app.infra.drives.snapshot().into_iter().flatten() {
        std::fs::remove_dir_all(&drive.endpoint().url.path).unwrap();
    }
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert!(waiting_drives_node(&server.app.infra).await.is_empty());
}
