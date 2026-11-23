//! The rebalance metadata (`rebalance.bin`): the statistics of a pool and the persisted form of them.
use crate::env::msgp;
use s3lite_metrics::metrics;
use s3lite_pools::HealingTrackerPersist;
use s3lite_pools::erasure_server_pool_rebalance::{
    PoolSpace, REBAL_NONE, REBAL_STARTED, RebalanceInfo, RebalanceMeta, RebalanceStats, Rstats,
    initial_pool_stats,
};
use s3lite_pools::erasure_server_pool_rebalance_gen::{rstats_marshal_msg, rstats_unmarshal_msg};
use s3lite_pools::pool_admin_types::{PoolSpaceInfo, RebalanceMetrics};
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{BucketConfigUpdates, buckets};
use s3lite_service_core::cmd::hub_ports::{PoolDecommissionControl, ReplicationStatsUpdates};
use s3lite_types::cmd::FileInfo;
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

fn version(name: &str, size: i64, latest: bool, deleted: bool, data_blocks: usize, parity_blocks: usize) -> FileInfo {
    let mut file_info = FileInfo { name: name.to_string(), size, is_latest: latest, deleted, ..Default::default() };
    file_info.erasure.data_blocks = data_blocks;
    file_info.erasure.parity_blocks = parity_blocks;
    file_info
}

#[test]
fn a_moved_version_counts_its_size_on_the_drives_and_its_object_only_when_it_is_the_latest() {
    let mut stats = RebalanceStats::default();
    stats.update("photos", &version("cat.jpg", 1000, true, false, 2, 2));
    assert_eq!((stats.num_objects, stats.num_versions, stats.bytes), (1, 1, 2000));
    assert_eq!((stats.bucket.as_str(), stats.object.as_str()), ("photos", "cat.jpg"));

    stats.update("photos", &version("cat.jpg", 300, false, false, 3, 1));
    assert_eq!((stats.num_objects, stats.num_versions, stats.bytes), (1, 2, 2400), "an older version is not another object");

    stats.update("docs", &version("marker", 0, false, true, 2, 2));
    assert_eq!((stats.num_versions, stats.bytes), (3, 2400), "a delete marker has no size on the drives");

    stats.update("docs", &version("broken", 500, true, false, 0, 2));
    assert_eq!((stats.num_objects, stats.num_versions, stats.bytes), (2, 4, 2400), "metadata without a layout adds no size instead of dividing by zero");
    assert_eq!((stats.bucket.as_str(), stats.object.as_str()), ("docs", "broken"));
}

fn busy_stats(seed: u64) -> RebalanceStats {
    RebalanceStats {
        init_free_space: 10 + seed,
        init_capacity: 100 + seed,
        buckets: vec!["a".to_string(), "b".to_string()],
        rebalanced_buckets: vec!["done".to_string()],
        bucket: "photos".to_string(),
        object: "cat.jpg".to_string(),
        num_objects: 3,
        num_versions: 5,
        bytes: 4096,
        participating: true,
        info: RebalanceInfo { start_time: Timestamp::now(), end_time: Timestamp::now(), status: REBAL_STARTED },
    }
}

#[test]
fn the_rebalance_state_survives_the_msgpack_encoding_and_every_truncation_of_it_is_refused() {
    let metadata = RebalanceMeta { stopped_at: Timestamp::now(), id: "a-rebalance".to_string(), percent_free_goal: 0.25, pool_stats: vec![Some(busy_stats(0)), None, Some(busy_stats(1))] };
    let bytes = metadata.marshal_msg(Vec::new()).unwrap();

    let mut decoded = RebalanceMeta::default();
    assert!(decoded.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((decoded.id.as_str(), decoded.percent_free_goal, decoded.stopped_at), ("a-rebalance", 0.25, metadata.stopped_at));
    assert_eq!(decoded.pool_stats.len(), 3);
    assert!(decoded.pool_stats[1].is_none(), "a nil pool stays nil");
    let (before, after) = (metadata.pool_stats[2].as_ref().unwrap(), decoded.pool_stats[2].as_ref().unwrap());
    assert_eq!((after.init_free_space, after.init_capacity), (before.init_free_space, before.init_capacity));
    assert_eq!((after.buckets.as_slice(), after.rebalanced_buckets.as_slice()), (before.buckets.as_slice(), before.rebalanced_buckets.as_slice()));
    assert_eq!((after.bucket.as_str(), after.object.as_str()), ("photos", "cat.jpg"));
    assert_eq!((after.num_objects, after.num_versions, after.bytes, after.participating), (3, 5, 4096, true));
    assert_eq!(after.info.status, REBAL_STARTED);
    assert_eq!((after.info.start_time, after.info.end_time), (before.info.start_time, before.info.end_time));
    assert_eq!(decoded.marshal_msg(Vec::new()).unwrap(), bytes, "the encoding is stable");

    for length in 0..bytes.len() {
        assert!(RebalanceMeta::default().unmarshal_msg(&bytes[..length]).is_err(), "a prefix of {length} bytes is complete");
    }
}

#[test]
fn unknown_keys_of_the_rebalance_state_are_skipped_and_a_wrong_type_is_refused() {
    let skipped = |key_order: &[&str]| {
        let mut bytes = msgp::append_map_header(Vec::new(), key_order.len() as u32 + 1);
        bytes = msgp::append_string(bytes, "future");
        bytes = msgp::append_array_header(bytes, 0);
        for key in key_order {
            bytes = msgp::append_string(bytes, key);
            bytes = msgp::append_nil(bytes);
        }
        bytes
    };
    let info_bytes = skipped(&[]);
    let mut info = RebalanceInfo::default();
    assert!(info.unmarshal_msg(&info_bytes).unwrap().is_empty());
    let mut stats = RebalanceStats::default();
    assert!(stats.unmarshal_msg(&info_bytes).unwrap().is_empty());
    let mut meta = RebalanceMeta::default();
    assert!(meta.unmarshal_msg(&info_bytes).unwrap().is_empty());

    let wrong_type = msgp::append_string(msgp::append_string(msgp::append_map_header(Vec::new(), 1), "rss"), "no array");
    assert!(RebalanceMeta::default().unmarshal_msg(&wrong_type).is_err());
}

#[test]
fn a_pool_takes_part_in_a_rebalance_only_when_it_has_less_free_space_than_the_goal() {
    let now = Timestamp::now();
    let buckets = vec!["a".to_string(), "b".to_string()];
    let emptier = initial_pool_stats(&buckets, &PoolSpace { available_space: 80, total_space: 100 }, 0.5, now);
    assert!(!emptier.participating);
    assert_eq!(emptier.info.status, REBAL_NONE);
    assert_eq!((emptier.init_free_space, emptier.init_capacity), (80, 100));

    let fuller = initial_pool_stats(&buckets, &PoolSpace { available_space: 20, total_space: 100 }, 0.5, now);
    assert!(fuller.participating);
    assert_eq!((fuller.info.status, fuller.info.start_time), (REBAL_STARTED, now));
    assert_eq!(fuller.buckets, buckets);
    assert!(fuller.rebalanced_buckets.is_empty());
}

#[test]
fn the_pool_space_and_the_empty_metrics_have_a_msgpack_form_too() {
    let space = PoolSpaceInfo { free: 40, total: 100, used: 60 };
    let bytes = space.marshal_msg(Vec::new()).unwrap();
    let mut decoded = PoolSpaceInfo::default();
    assert!(decoded.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((decoded.free, decoded.total, decoded.used), (40, 100, 60));
    for length in 0..bytes.len() {
        assert!(PoolSpaceInfo::default().unmarshal_msg(&bytes[..length]).is_err(), "a prefix of {length} bytes is complete");
    }
    let with_unknown = msgp::append_int64(msgp::append_string(msgp::append_map_header(Vec::new(), 1), "Other"), 7);
    assert!(PoolSpaceInfo::default().unmarshal_msg(&with_unknown).unwrap().is_empty());

    let metrics = RebalanceMetrics::default();
    let empty = metrics.marshal_msg(Vec::new()).unwrap();
    assert!(RebalanceMetrics::default().unmarshal_msg(&empty).unwrap().is_empty());
    assert!(RebalanceMetrics::default().unmarshal_msg(&with_unknown).unwrap().is_empty());
    assert!(RebalanceMetrics::default().unmarshal_msg(&[]).is_err());
}

#[test]
fn a_list_of_pool_statistics_keeps_its_gaps_and_refuses_what_is_cut_short() {
    let mut stats: Rstats = vec![None, Some(busy_stats(3)), None];
    let bytes = rstats_marshal_msg(&stats, Vec::new()).unwrap();
    let mut decoded: Rstats = vec![Some(RebalanceStats::default())];
    assert!(rstats_unmarshal_msg(&mut decoded, &bytes).unwrap().is_empty());
    assert!(decoded[0].is_none() && decoded[2].is_none());
    assert_eq!(decoded[1].as_ref().unwrap().init_free_space, 13);
    for length in 0..bytes.len() {
        assert!(rstats_unmarshal_msg(&mut Vec::new(), &bytes[..length]).is_err(), "a prefix of {length} bytes is complete");
    }
    stats.clear();
    assert_eq!(rstats_marshal_msg(&stats, Vec::new()).unwrap(), vec![0x90]);
    let announced_but_missing = msgp::append_array_header(Vec::new(), 1000);
    assert!(rstats_unmarshal_msg(&mut Vec::new(), &announced_but_missing).is_err(), "a count that the bytes cannot hold");
}
