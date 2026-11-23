use crate::cmd::bucket_stats::{
    BucketReplicationStat, BucketReplicationStats, BucketStats, BucketStatsMap, ReplQNodeStats,
    ReplicationLatency, ReplicationQueueStats,
};
use crate::cmd::object_api_datatypes::{
    BucketInfo, CompleteMultipartUpload, CompletePart, DeletedObjectInfo, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, PartInfo, ReplicateObjectInfo, TransitionedObject,
};
use crate::cmd::xl_storage_format_v1::{ChecksumInfo, StatInfo, XlMetaV1Object};
use crate::cmd::xl_storage_format_v2::{XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2Version, XlMetaV2VersionHeader};
use crate::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, QStat, RStat, RTimedMetrics, ReplicateDecision,
    ReplicateTargetDecision, ReplicationLastHour, ReplicationLastMinute, ReplicationMRFStats,
    ReplicationState, ResyncDecision, ResyncTargetDecision, SMA, XferStats,
};
use crate::reloc::usage_cache::{
    AllTierStats, CurrentScannerCycle, DataUsageCache, DataUsageCacheInfo, DataUsageEntry,
    SizeHistogram, TierStats, VersionsHistogram,
};
use crate::codec_check_tests::codec;
use std::collections::HashMap;
use crate::codec_tests::part_info::part_info;
use crate::codec_tests::part_info::all_tier_stats;
use crate::codec_tests::part_info::moment;
use crate::codec_tests::part_info::multipart_info;
use crate::codec_tests::part_info::object_info;
use crate::codec_tests::part_info::sma;
use crate::codec_tests::part_info::text;
use crate::codec_tests::part_info::tier_stats;
use crate::codec_tests::part_info::transitioned;
use crate::codec_tests::part_info::usage_entry;
use crate::codec_tests::part_info::xfer;

codec!(bucket_info, BucketInfo, BucketInfo { name: text("b"), created: moment(), deleted: moment(), versioning: true, object_locking: true });

codec!(complete_part, CompletePart, CompletePart {
    part_number: 1,
    e_tag: text("etag"),
    size: 2,
    checksum_crc32: text("a"),
    checksum_crc32_c: text("b"),
    checksum_sha1: text("c"),
    checksum_sha256: text("d"),
    checksum_crc64_nvme: text("e"),
});

codec!(complete_multipart_upload, CompleteMultipartUpload, CompleteMultipartUpload { parts: vec![CompletePart { part_number: 1, ..Default::default() }] });

codec!(deleted_object_info, DeletedObjectInfo, DeletedObjectInfo { bucket: text("b"), name: text("n"), mod_time: moment(), version_id: text("v"), is_latest: true });

codec!(list_multiparts_info, ListMultipartsInfo, ListMultipartsInfo {
    key_marker: text("km"),
    upload_id_marker: text("um"),
    next_key_marker: text("nk"),
    next_upload_id_marker: text("nu"),
    max_uploads: 10,
    is_truncated: true,
    uploads: vec![multipart_info()],
    prefix: text("p"),
    delimiter: text("/"),
    common_prefixes: vec![text("a/")],
    encoding_type: text("url"),
});

codec!(list_object_versions_info, ListObjectVersionsInfo, ListObjectVersionsInfo {
    is_truncated: true,
    next_marker: text("m"),
    next_version_id_marker: text("v"),
    objects: vec![object_info()],
    prefixes: vec![text("a/")],
});

codec!(list_objects_info, ListObjectsInfo, ListObjectsInfo { is_truncated: true, next_marker: text("m"), objects: vec![object_info()], prefixes: vec![text("a/")] });

codec!(list_objects_v2_info, ListObjectsV2Info, ListObjectsV2Info {
    is_truncated: true,
    continuation_token: text("c"),
    next_continuation_token: text("n"),
    objects: vec![object_info()],
    prefixes: vec![text("a/")],
});

codec!(list_parts_info, ListPartsInfo, ListPartsInfo {
    bucket: text("b"),
    object: text("o"),
    upload_id: text("u"),
    storage_class: text("STANDARD"),
    part_number_marker: 1,
    next_part_number_marker: 2,
    max_parts: 3,
    is_truncated: true,
    parts: vec![part_info()],
    user_defined: HashMap::from([(text("k"), text("v"))]),
    checksum_algorithm: text("CRC32"),
    checksum_type: text("FULL_OBJECT"),
});

codec!(multipart_info_codec, MultipartInfo, multipart_info());

codec!(new_multipart_upload_result, NewMultipartUploadResult, NewMultipartUploadResult { upload_id: text("u"), checksum_algo: text("CRC32"), checksum_type: text("COMPOSITE") });

codec!(object_info_full, ObjectInfo, object_info());

codec!(object_info_empty, ObjectInfo, ObjectInfo::default());

codec!(part_info_codec, PartInfo, part_info());

codec!(replicate_object_info, ReplicateObjectInfo, ReplicateObjectInfo {
    name: text("n"),
    bucket: text("b"),
    version_id: text("v"),
    e_tag: text("e"),
    size: 1,
    actual_size: 2,
    mod_time: moment(),
    user_tags: text("a=b"),
    ssec: true,
    replication_status_internal: text("arn=PENDING;"),
    version_purge_status_internal: text("arn=PENDING;"),
    replication_state: ReplicationState { replication_status_internal: text("arn=PENDING;"), ..Default::default() },
    delete_marker: true,
    event_type: text("event"),
    retry_count: 2,
    reset_id: text("reset"),
    target_arn: text("arn"),
    target_statuses: HashMap::from([(text("arn"), Default::default())]),
    target_purge_statuses: HashMap::from([(text("arn"), Default::default())]),
    replication_timestamp: moment(),
    checksum: vec![1],
    ..Default::default()
});

codec!(transitioned_object, TransitionedObject, transitioned());

// ---- the remaining wire types: the default value, so that every field is written and read once ----

codec!(repl_qnode_stats_default, ReplQNodeStats, ReplQNodeStats::default());

codec!(replication_latency_default, ReplicationLatency, ReplicationLatency::default());

codec!(replication_queue_stats_default, ReplicationQueueStats, ReplicationQueueStats::default());

codec!(bucket_replication_stat_default, BucketReplicationStat, BucketReplicationStat::default());

codec!(bucket_replication_stats_default, BucketReplicationStats, BucketReplicationStats::default());

codec!(bucket_stats_default, BucketStats, BucketStats::default());

codec!(bucket_stats_map_default, BucketStatsMap, BucketStatsMap::default());

codec!(checksum_info_default, ChecksumInfo, ChecksumInfo::default());

codec!(stat_info_default, StatInfo, StatInfo::default());

codec!(xl_meta_v1_object_default, XlMetaV1Object, XlMetaV1Object::default());

codec!(xl_meta_v2_delete_marker_default, XlMetaV2DeleteMarker, XlMetaV2DeleteMarker::default());

codec!(xl_meta_v2_object_default, XlMetaV2Object, XlMetaV2Object::default());

codec!(xl_meta_v2_version_default, XlMetaV2Version, XlMetaV2Version::default());

codec!(xl_meta_v2_version_header_default, XlMetaV2VersionHeader, XlMetaV2VersionHeader::default());

codec!(replicate_decision_default, ReplicateDecision, ReplicateDecision::default());

codec!(replication_state_default, ReplicationState, ReplicationState::default());

codec!(resync_decision_default, ResyncDecision, ResyncDecision::default());

codec!(resync_target_decision_default, ResyncTargetDecision, ResyncTargetDecision::default());

codec!(active_worker_stat_default, ActiveWorkerStat, ActiveWorkerStat::default());

codec!(in_queue_metric_default, InQueueMetric, InQueueMetric::default());

codec!(qstat_default, QStat, QStat::default());

codec!(replication_mrfstats_default, ReplicationMRFStats, ReplicationMRFStats::default());

codec!(sma_default, SMA, SMA::default());

codec!(xfer_stats_default, XferStats, XferStats::default());

codec!(replication_last_hour_default, ReplicationLastHour, ReplicationLastHour::default());

codec!(replication_last_minute_default, ReplicationLastMinute, ReplicationLastMinute::default());

codec!(rstat_default, RStat, RStat::default());

codec!(rtimed_metrics_default, RTimedMetrics, RTimedMetrics::default());

codec!(all_tier_stats_default, AllTierStats, AllTierStats::default());

codec!(current_scanner_cycle_default, CurrentScannerCycle, CurrentScannerCycle::default());

codec!(data_usage_cache_default, DataUsageCache, DataUsageCache::default());

codec!(data_usage_cache_info_default, DataUsageCacheInfo, DataUsageCacheInfo::default());

codec!(data_usage_entry_default, DataUsageEntry, DataUsageEntry::default());

codec!(size_histogram_default, SizeHistogram, SizeHistogram::default());

codec!(tier_stats_default, TierStats, TierStats::default());

codec!(versions_histogram_default, VersionsHistogram, VersionsHistogram::default());

codec!(all_tier_stats_filled, AllTierStats, all_tier_stats());

codec!(tier_stats_filled, TierStats, tier_stats());

codec!(current_scanner_cycle_filled, CurrentScannerCycle, CurrentScannerCycle { current: 1, next: 2, started: moment(), cycle_completed: vec![moment(), moment()] });

codec!(data_usage_entry_filled, DataUsageEntry, usage_entry());

codec!(data_usage_cache_info_filled, DataUsageCacheInfo, DataUsageCacheInfo { name: text("bucket"), next_cycle: 2, last_update: moment(), skip_healing: true, ..Default::default() });

codec!(data_usage_cache_filled, DataUsageCache, DataUsageCache {
    info: DataUsageCacheInfo { name: text("bucket"), next_cycle: 2, last_update: moment(), skip_healing: true, ..Default::default() },
    cache: HashMap::from([(text("bucket"), usage_entry())]),
});

codec!(replicate_decision_filled, ReplicateDecision, ReplicateDecision {
    targets_map: HashMap::from([(text("arn"), ReplicateTargetDecision { replicate: true, synchronous: true, arn: text("arn"), id: text("id") })]),
});

codec!(resync_decision_filled, ResyncDecision, ResyncDecision {
    targets: Some(HashMap::from([(text("arn"), ResyncTargetDecision { replicate: true, reset_id: text("reset"), reset_before_date: moment() })])),
});

codec!(sma_filled, SMA, sma());

codec!(xfer_stats_filled, XferStats, xfer());

codec!(active_worker_stat_filled, ActiveWorkerStat, ActiveWorkerStat { curr: 1, avg: 2.0, max: 3, hist: Default::default() });

codec!(q_stat_filled, QStat, QStat { count: 1.5, bytes: 2.5 });

codec!(replication_mrf_stats_filled, ReplicationMRFStats, ReplicationMRFStats { last_failed_count: 1, total_dropped_count: 2, total_dropped_bytes: 3 });

codec!(r_stat_filled, RStat, RStat { count: 1, bytes: 2 });

codec!(r_timed_metrics_filled, RTimedMetrics, RTimedMetrics {
    since_uptime: RStat { count: 1, bytes: 2 },
    err_counts: HashMap::from([(text("timeout"), 3)]),
    ..Default::default()
});

codec!(repl_q_node_stats_filled, ReplQNodeStats, ReplQNodeStats {
    node_name: text("node"),
    uptime: 5,
    xfer_stats: HashMap::from([(Default::default(), xfer())]),
    tgt_xfer_stats: HashMap::from([(text("arn"), HashMap::from([(Default::default(), xfer())]))]),
    ..Default::default()
});

codec!(replication_queue_stats_filled, ReplicationQueueStats, ReplicationQueueStats {
    nodes: vec![ReplQNodeStats { node_name: text("node"), ..Default::default() }],
    uptime: 7,
});

codec!(bucket_replication_stats_filled, BucketReplicationStats, BucketReplicationStats {
    stats: HashMap::from([(text("arn"), BucketReplicationStat { replicated_size: 1, replica_size: 2, replicated_count: 3, ..Default::default() })]),
    replicated_size: 4,
    replica_size: 5,
    replicated_count: 6,
    replica_count: 7,
    ..Default::default()
});

codec!(bucket_stats_map_filled, BucketStatsMap, BucketStatsMap {
    stats: HashMap::from([(text("bucket"), BucketStats { uptime: 9, ..Default::default() })]),
    timestamp: moment(),
});
