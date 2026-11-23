//! The calls of the notification system that gather the statistics of the tiers and the backlog of the replication from the
//! peers (a real grid for the first, HTTP for the second) and from the node itself.
use crate::cluster::Cluster;
use crate::common::ctx;
use s3lite_rpc_proto::cmd::PEER_REST_METHOD_GET_REPLICATION_MRF;
use s3lite_services::admin_types::ReplicationMRF;
use s3lite_iam::AuthPorts;
use s3lite_replication::bucket_replication_utils::{MRFReplicateEntries, MRFReplicateEntry};
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_service_core::cmd::{
    BucketMetadataRegistry, DailyAllTierStats, GET_LAST_DAY_TIER_STATS_RPC, LastDayTierStats,
};
use s3lite_service_core::cmd::hub_ports::{ClusterMetricStreams, ClusterUsageReports};
use s3lite_service_core::cmd::peer_rest_client::PeerRESTClientRoot;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_time::Timestamp;
use s3lite_types::reloc::usage_cache::TierStats;
use tokio::sync::mpsc;

fn tier_stats(total_size: u64, num_versions: i64, num_objects: i64) -> DailyAllTierStats {
    let mut cold = LastDayTierStats { updated_at: Timestamp::now(), ..Default::default() };
    cold.bins[5] = TierStats { total_size, num_versions, num_objects };
    DailyAllTierStats([("COLD".to_string(), cold)].into_iter().collect())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tier_statistics_of_the_peers_that_answer_are_added_up_and_a_peer_that_refuses_is_left_out() {
    let cluster = Cluster::start("sets-tiers", 3).await;
    cluster.answer(0, &GET_LAST_DAY_TIER_STATS_RPC, "tiers", |_| Ok(tier_stats(1000, 3, 2)));
    cluster.answer(1, &GET_LAST_DAY_TIER_STATS_RPC, "tiers", |_| Err("no tiers on this peer".to_string()));
    cluster.answer(2, &GET_LAST_DAY_TIER_STATS_RPC, "tiers", |_| Ok(tier_stats(250, 1, 4)));

    let merged = cluster.sys().get_last_day_tier_stats(&ctx()).await;

    let cold = merged.get("COLD").expect("the tier of the peers");
    assert_eq!((cold.bins[5].total_size, cold.bins[5].num_versions, cold.bins[5].num_objects), (1250, 4, 6), "the hour of both peers is added up");
    assert_eq!(cluster.calls_of("tiers").len(), 3, "every peer is asked, also the one that refuses");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_peers_all_refuse_reports_the_tier_statistics_of_its_own() {
    let cluster = Cluster::start("sets-tiers-alone", 2).await;
    cluster.answer_all(&GET_LAST_DAY_TIER_STATS_RPC, "tiers", |_| Err("no tiers on this peer".to_string()));

    let merged = cluster.sys().get_last_day_tier_stats(&ctx()).await;

    assert!(merged.get("COLD").is_none(), "nothing of the peers is in the statistics");
    assert_eq!(cluster.calls_of("tiers").len(), 2);
}

fn entry(node: &str, object: &str, version: &str, retries: i32) -> ReplicationMRF {
    ReplicationMRF { node_name: node.to_string(), bucket: "photos".to_string(), object: object.to_string(), version_id: version.to_string(), retry_count: retries, err: String::new() }
}

/// What a peer streams over REST: the entries, one after the other.
fn stream_of(entries: &[ReplicationMRF]) -> Vec<u8> {
    let mut body = Vec::new();
    {
        let mut encoder = s3lite_rpc_client::gob::new_encoder(&mut body);
        for item in entries {
            encoder.encode_value(item).expect("an entry of the backlog");
        }
    }
    body
}

fn local_backlog_file(cluster: &Cluster) -> std::path::PathBuf {
    let node = cluster.server.app.cells.rt.local_node_name_hex.read().clone();
    cluster.server.meta_path(0, &format!("buckets/.replication/mrf/{node}.bin"))
}

/// The failed objects this node saved: the replication of the node reads the file once.
fn save_local_backlog(cluster: &Cluster) {
    let path = local_backlog_file(cluster);
    std::fs::create_dir_all(path.parent().expect("a directory")).expect("the directory of the backlog");
    let mut saved = MRFReplicateEntries { version: 1, ..Default::default() };
    saved.entries.insert("v-local".to_string(), MRFReplicateEntry { bucket: "photos".to_string(), object: "local.jpg".to_string(), retry_count: 3, ..Default::default() });
    saved.entries.insert("v-other".to_string(), MRFReplicateEntry { bucket: "documents".to_string(), object: "other.txt".to_string(), retry_count: 1, ..Default::default() });
    std::fs::write(path, saved.marshal_msg(vec![1u8, 0, 1, 0]).expect("the backlog")).expect("the file of the backlog");
}

async fn rows(mut receiver: mpsc::Receiver<ReplicationMRF>) -> Vec<(String, String, String, i32)> {
    let mut rows = Vec::new();
    while let Some(item) = receiver.recv().await {
        rows.push((item.node_name, item.object, item.version_id, item.retry_count));
    }
    rows.sort();
    rows
}

fn row(node: &str, object: &str, version: &str, retries: i32) -> (String, String, String, i32) {
    (node.to_string(), object.to_string(), version.to_string(), retries)
}

fn mrf_requests(cluster: &Cluster, peer: usize) -> usize {
    cluster.peers[peer].rest_requests.lock().unwrap().iter().filter(|request| request.path().ends_with(PEER_REST_METHOD_GET_REPLICATION_MRF)).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_backlog_of_all_nodes_is_merged_into_one_stream_and_a_peer_that_fails_is_left_out() {
    let cluster = Cluster::start("sets-mrf-all", 2).await;
    *cluster.server.app.cells.rt.local_node_name.write() = "node-a:9000".to_string();
    save_local_backlog(&cluster);
    cluster.rest_answer(0, PEER_REST_METHOD_GET_REPLICATION_MRF, 200, stream_of(&[entry("peer-a", "a.jpg", "v1", 1), entry("peer-a", "b.jpg", "v2", 2)]));
    // the second peer answers nothing

    let merged = cluster.sys().get_replication_mrf(&ctx(), "photos", "all").await;

    assert_eq!(rows(merged).await, vec![row("node-a:9000", "local.jpg", "v-local", 3), row("peer-a", "a.jpg", "v1", 1), row("peer-a", "b.jpg", "v2", 2)], "the backlog of the bucket of every node that answered");
    assert_eq!((mrf_requests(&cluster, 0), mrf_requests(&cluster, 1)), (1, 1), "both peers were asked");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_backlog_of_one_peer_is_asked_from_that_peer_only() {
    let cluster = Cluster::start("sets-mrf-peer", 2).await;
    *cluster.server.app.cells.rt.local_node_name.write() = "node-a:9000".to_string();
    save_local_backlog(&cluster);
    cluster.rest_answer(0, PEER_REST_METHOD_GET_REPLICATION_MRF, 200, stream_of(&[entry("peer-a", "a.jpg", "v1", 1)]));
    cluster.rest_answer(1, PEER_REST_METHOD_GET_REPLICATION_MRF, 200, stream_of(&[entry("peer-b", "c.jpg", "v3", 0)]));
    let second = cluster.addresses()[1].clone();

    let merged = cluster.sys().get_replication_mrf(&ctx(), "photos", &second).await;

    assert_eq!(rows(merged).await, vec![row("peer-b", "c.jpg", "v3", 0)]);
    assert_eq!((mrf_requests(&cluster, 0), mrf_requests(&cluster, 1)), (0, 1), "only the named peer is asked");
    assert!(local_backlog_file(&cluster).exists(), "the backlog of the node itself was not asked for, so it is not taken");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_backlog_of_the_node_itself_is_asked_from_no_peer() {
    let cluster = Cluster::start("sets-mrf-local", 2).await;
    *cluster.server.app.cells.rt.local_node_name.write() = "node-a:9000".to_string();
    save_local_backlog(&cluster);
    cluster.rest_answer(0, PEER_REST_METHOD_GET_REPLICATION_MRF, 200, stream_of(&[entry("peer-a", "a.jpg", "v1", 1)]));

    let merged = cluster.sys().get_replication_mrf(&ctx(), "photos", "node-a:9000").await;

    assert_eq!(rows(merged).await, vec![row("node-a:9000", "local.jpg", "v-local", 3)], "only the entries of the bucket");
    assert_eq!((mrf_requests(&cluster, 0), mrf_requests(&cluster, 1)), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_that_gives_up_stops_the_forwarding_of_the_replication_backlog() {
    let cluster = Cluster::start("sets-mrf-cancel", 1).await;
    *cluster.server.app.cells.rt.local_node_name.write() = "node-a:9000".to_string();
    save_local_backlog(&cluster);
    let entries: Vec<ReplicationMRF> = (0..50).map(|number| entry("peer-a", &format!("object-{number}.jpg"), &format!("v{number}"), 0)).collect();
    cluster.rest_answer(0, PEER_REST_METHOD_GET_REPLICATION_MRF, 200, stream_of(&entries));
    let caller = ctx();

    let mut merged = cluster.sys().get_replication_mrf(&caller, "photos", "all").await;
    caller.cancel();
    let mut rest = 0;
    while merged.recv().await.is_some() {
        rest += 1;
    }

    assert!(rest <= 51, "the stream ends when the caller is gone: {rest} entries");
}
