//! The msgp codecs of the wire types: every codec encodes, decodes to the same bytes, leaves what follows its value,
//! rejects every strict prefix of its encoding, and the map codecs skip fields they do not know.
use crate::cmd::*;
use crate::domain::types::*;
use crate::reloc::replication::*;
use crate::reloc::usage_cache::*;
use s3lite_time::Timestamp;
use std::collections::HashMap;

/// Encodes `sample`, decodes it back and checks the behaviour every generated codec shares.
fn check_codec<T: Default>(
    name: &str,
    sample: &T,
    marshal: impl Fn(&T, Vec<u8>) -> anyhow::Result<Vec<u8>>,
    unmarshal: impl for<'a> Fn(&mut T, &'a [u8]) -> anyhow::Result<&'a [u8]>,
) {
    let bytes = marshal(sample, Vec::new()).unwrap();
    let appended = marshal(sample, vec![0xaa]).unwrap();
    assert_eq!((appended[0], &appended[1..]), (0xaa, &bytes[..]), "{name}: marshal appends to the buffer it is given");

    let mut decoded = T::default();
    assert!(unmarshal(&mut decoded, &bytes).unwrap().is_empty(), "{name}: the whole value is consumed");
    assert_eq!(marshal(&decoded, Vec::new()).unwrap(), bytes, "{name}: decode then encode gives the same bytes");

    let mut with_tail = bytes.clone();
    with_tail.push(0xc0);
    assert_eq!(unmarshal(&mut T::default(), &with_tail).unwrap(), &[0xc0], "{name}: what follows the value is returned");

    for length in 0..bytes.len() {
        assert!(unmarshal(&mut T::default(), &bytes[..length]).is_err(), "{name}: a prefix of {length} bytes must not decode");
    }

    if let Some(with_unknown) = with_unknown_field(&bytes) {
        let mut skipped = T::default();
        assert!(unmarshal(&mut skipped, &with_unknown).unwrap().is_empty(), "{name}: an unknown field is skipped");
        assert_eq!(marshal(&skipped, Vec::new()).unwrap(), bytes, "{name}: the unknown field leaves no trace");
    }
}

/// `bytes` (a msgpack map) with one more entry, `"zz": 1`, that no codec knows; `None` when `bytes` is not a map.
fn with_unknown_field(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut extended = bytes.to_vec();
    match bytes.first()? {
        header @ 0x80..=0x8e => extended[0] = header + 1,
        0xde => {
            let count = u16::from_be_bytes([bytes[1], bytes[2]]) + 1;
            extended[1..3].copy_from_slice(&count.to_be_bytes());
        }
        _ => return None,
    }
    extended.extend_from_slice(&[0xa2, b'z', b'z', 0x01]);
    Some(extended)
}

/// What an encoder returns: the bytes, or (for the codecs that can fail) a result holding them.
trait Encoded {
    fn into_result(self) -> anyhow::Result<Vec<u8>>;
}

impl Encoded for Vec<u8> {
    fn into_result(self) -> anyhow::Result<Vec<u8>> {
        Ok(self)
    }
}

impl Encoded for anyhow::Result<Vec<u8>> {
    fn into_result(self) -> anyhow::Result<Vec<u8>> {
        self
    }
}

macro_rules! codec {
    ($test:ident, $type:ty, $sample:expr) => {
        #[test]
        fn $test() {
            let sample: $type = $sample;
            check_codec(
                stringify!($type),
                &sample,
                |value: &$type, bytes| value.marshal_msg(bytes).into_result(),
                |value: &mut $type, bytes| value.unmarshal_msg(bytes),
            );
        }
    };
}

codec!(acc_elem, AccElem, AccElem { total: 5, size: 6, n: 7 });
codec!(last_minute_latency, LastMinuteLatency, {
    let mut latency = LastMinuteLatency::default();
    latency.totals[3] = AccElem { total: 1, size: 2, n: 3 };
    latency.last_sec = 99;
    latency
});
codec!(last_minute_histogram, LastMinuteHistogram, LastMinuteHistogram::default());

codec!(batch_job_kv, BatchJobKV, BatchJobKV { key: "k".into(), value: "v".into(), ..Default::default() });
codec!(batch_job_notification, BatchJobNotification, BatchJobNotification { endpoint: "e".into(), token: "t".into(), ..Default::default() });
codec!(batch_job_retry, BatchJobRetry, BatchJobRetry { attempts: 3, delay: 1_000_000_000, ..Default::default() });
codec!(batch_job_snowball_set, BatchJobSnowball, BatchJobSnowball {
    disable: Some(true),
    batch: Some(10),
    in_memory: Some(false),
    compress: Some(true),
    smaller_than: Some("64MiB".into()),
    skip_errs: Some(false),
    ..Default::default()
});
codec!(batch_job_snowball_unset, BatchJobSnowball, BatchJobSnowball::default());
codec!(batch_job_size, BatchJobSize, BatchJobSize(4096));
codec!(batch_job_size_filter, BatchJobSizeFilter, BatchJobSizeFilter { upper_bound: BatchJobSize(1), lower_bound: BatchJobSize(2), ..Default::default() });

// ---- storage REST types ----

fn moment() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 123_456_789)
}

fn text(value: &str) -> String {
    value.to_string()
}

fn part() -> ObjectPartInfo {
    ObjectPartInfo {
        e_tag: text("etag"),
        number: 1,
        size: 10,
        actual_size: 20,
        mod_time: moment(),
        index: vec![1, 2],
        checksums: Some(HashMap::from([(text("CRC32"), text("abc"))])),
        error: text("part error"),
    }
}

fn erasure() -> ErasureInfo {
    ErasureInfo {
        algorithm: text("ReedSolomon"),
        data_blocks: 4,
        parity_blocks: 2,
        block_size: 1 << 20,
        index: 1,
        distribution: vec![1, 2, 3, 4, 5, 6],
        checksums: vec![ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: vec![1, 2] }],
    }
}

fn file_info() -> FileInfo {
    FileInfo {
        volume: text("volume"),
        name: text("name"),
        version_id: text("version"),
        is_latest: true,
        deleted: true,
        transition_status: text("complete"),
        transitioned_obj_name: text("object"),
        transition_tier: text("tier"),
        transition_version_id: text("tier version"),
        expire_restored: true,
        data_dir: text("data dir"),
        xlv1: true,
        ..file_info_stored()
    }
}

/// The part of the sample that the version stores: times, sizes, parts, erasure layout and replication.
fn file_info_stored() -> FileInfo {
    FileInfo {
        mod_time: moment(),
        size: 12,
        mode: 0o644,
        written_by_version: 3,
        metadata: HashMap::from([(text("key"), text("value"))]),
        parts: vec![part()],
        erasure: erasure(),
        mark_deleted: true,
        replication_state: ReplicationState {
            replication_status_internal: text("arn=COMPLETED;"),
            targets: HashMap::from([(text("arn"), Default::default())]),
            purge_targets: HashMap::from([(text("arn"), Default::default())]),
            reset_statuses_map: HashMap::from([(text("arn"), text("reset"))]),
            ..Default::default()
        },
        data: Some(vec![1, 2, 3]),
        num_versions: 2,
        successor_mod_time: moment(),
        fresh: true,
        idx: 4,
        checksum: Some(vec![9]),
        versioned: true,
        ..Default::default()
    }
}

fn delete_options() -> DeleteOptions {
    DeleteOptions { recursive: true, immediate: true, undo_write: true, old_data_dir: text("old"), ..Default::default() }
}

codec!(file_info_full, FileInfo, file_info());
codec!(file_info_empty, FileInfo, FileInfo::default());
codec!(object_part_info, ObjectPartInfo, part());
codec!(object_part_info_empty, ObjectPartInfo, ObjectPartInfo::default());
codec!(erasure_info, ErasureInfo, erasure());
codec!(base_options, BaseOptions, BaseOptions::default());
codec!(check_parts_handler_params, CheckPartsHandlerParams, CheckPartsHandlerParams { disk_id: text("d"), volume: text("v"), file_path: text("p"), fi: file_info() });
codec!(check_parts_resp, CheckPartsResp, CheckPartsResp { results: vec![1, 2] });
codec!(delete_bulk_req, DeleteBulkReq, DeleteBulkReq { paths: vec![text("a"), text("b")] });
codec!(delete_file_handler_params, DeleteFileHandlerParams, DeleteFileHandlerParams { disk_id: text("d"), volume: text("v"), file_path: text("p"), opts: delete_options() });
codec!(delete_options_set, DeleteOptions, delete_options());
codec!(delete_version_handler_params, DeleteVersionHandlerParams, DeleteVersionHandlerParams {
    disk_id: text("d"),
    volume: text("v"),
    file_path: text("p"),
    force_del_marker: true,
    opts: delete_options(),
    fi: file_info(),
});
codec!(delete_versions_errs_resp, DeleteVersionsErrsResp, DeleteVersionsErrsResp { errs: vec![text("e"), text("")] });
codec!(disk_info, DiskInfo, DiskInfo {
    total: 1,
    free: 2,
    used: 3,
    used_inodes: 4,
    free_inodes: 5,
    major: 6,
    minor: 7,
    nr_requests: 8,
    fs_type: text("xfs"),
    root_disk: true,
    healing: true,
    scanning: true,
    endpoint: text("http://n/d"),
    mount_path: text("/d"),
    id: text("id"),
    rotational: true,
    metrics: DiskMetrics {
        last_minute: HashMap::from([(text("PUT"), Default::default())]),
        api_calls: HashMap::from([(text("PUT"), 3)]),
        total_waiting: 1,
        total_errors_availability: 2,
        total_errors_timeout: 3,
        total_writes: 4,
        total_deletes: 5,
    },
    error: text("disk error"),
});
codec!(disk_info_empty, DiskInfo, DiskInfo::default());
codec!(disk_info_options, DiskInfoOptions, DiskInfoOptions { disk_id: text("d"), metrics: true, no_op: true });
codec!(file_info_versions, FileInfoVersions, FileInfoVersions {
    volume: text("v"),
    name: text("n"),
    latest_mod_time: moment(),
    versions: vec![file_info()],
    free_versions: vec![file_info()],
});
codec!(files_info, FilesInfo, FilesInfo { files: vec![file_info()], is_truncated: true });
codec!(list_dir_result, ListDirResult, ListDirResult { entries: vec![text("a/"), text("b")] });
codec!(local_disk_ids, LocalDiskIDs, LocalDiskIDs { i_ds: vec![text("id")] });
codec!(metadata_handler_params, MetadataHandlerParams, MetadataHandlerParams {
    disk_id: text("d"),
    volume: text("v"),
    orig_volume: text("o"),
    file_path: text("p"),
    update_opts: UpdateMetadataOpts { no_persistence: true },
    fi: file_info(),
});
codec!(raw_file_info_set, RawFileInfo, RawFileInfo { buf: Some(vec![1, 2]) });
codec!(raw_file_info_unset, RawFileInfo, RawFileInfo::default());
codec!(read_all_handler_params, ReadAllHandlerParams, ReadAllHandlerParams { disk_id: text("d"), volume: text("v"), file_path: text("p") });
codec!(read_parts_req, ReadPartsReq, ReadPartsReq { paths: vec![text("a")] });
codec!(read_parts_resp, ReadPartsResp, ReadPartsResp { infos: vec![Some(Box::new(part())), None] });
codec!(rename_data_handler_params, RenameDataHandlerParams, RenameDataHandlerParams {
    disk_id: text("d"),
    src_volume: text("sv"),
    src_path: text("sp"),
    dst_volume: text("dv"),
    dst_path: text("dp"),
    fi: file_info(),
    opts: RenameOptions::default(),
});
codec!(rename_data_inline_handler_params, RenameDataInlineHandlerParams, RenameDataInlineHandlerParams {
    rename_data_handler_params: RenameDataHandlerParams { disk_id: text("d"), fi: file_info(), ..Default::default() },
});
codec!(rename_data_resp, RenameDataResp, RenameDataResp { sign: vec![1, 2], old_data_dir: text("old") });
codec!(rename_file_handler_params, RenameFileHandlerParams, RenameFileHandlerParams {
    disk_id: text("d"),
    src_volume: text("sv"),
    src_file_path: text("sp"),
    dst_volume: text("dv"),
    dst_file_path: text("dp"),
});
codec!(rename_options, RenameOptions, RenameOptions::default());
codec!(rename_part_handler_params, RenamePartHandlerParams, RenamePartHandlerParams {
    disk_id: text("d"),
    src_volume: text("sv"),
    src_file_path: text("sp"),
    dst_volume: text("dv"),
    dst_file_path: text("dp"),
    meta: vec![1],
    skip_parent: text("skip"),
});
codec!(update_metadata_opts, UpdateMetadataOpts, UpdateMetadataOpts { no_persistence: true });
codec!(vol_info, VolInfo, VolInfo { name: text("vol"), created: moment(), count: 2, deleted: moment() });
codec!(write_all_handler_params, WriteAllHandlerParams, WriteAllHandlerParams { disk_id: text("d"), volume: text("v"), file_path: text("p"), buf: vec![1, 2, 3] });

#[test]
fn volumes_info_codec() {
    let volumes: VolsInfo = vec![VolInfo { name: text("a"), created: moment(), count: 1, deleted: moment() }, VolInfo::default()];
    check_codec(
        "VolsInfo",
        &volumes,
        |value: &VolsInfo, bytes| vols_info_marshal_msg(value, bytes),
        |value: &mut VolsInfo, bytes| vols_info_unmarshal_msg(value, bytes),
    );
}

// ---- object API types ----

fn transitioned() -> TransitionedObject {
    TransitionedObject { name: text("n"), version_id: text("v"), tier: text("t"), free_version: true, status: text("complete") }
}

fn object_info() -> ObjectInfo {
    ObjectInfo {
        bucket: text("bucket"),
        name: text("name"),
        mod_time: moment(),
        size: 5,
        actual_size: Some(6),
        is_dir: true,
        e_tag: text("etag"),
        version_id: text("version"),
        is_latest: true,
        delete_marker: true,
        transitioned_object: transitioned(),
        restore_expires: moment(),
        restore_ongoing: true,
        content_type: text("text/plain"),
        content_encoding: text("gzip"),
        expires: moment(),
        cache_control: text("no-cache"),
        storage_class: text("STANDARD"),
        replication_status_internal: text("arn=COMPLETED;"),
        user_defined: HashMap::from([(text("x-amz-meta-k"), text("v"))]),
        user_tags: text("a=b"),
        parts: vec![part()],
        ..object_info_bookkeeping()
    }
}

/// The part of the sample that only the server keeps: flags, counters and the replication text.
fn object_info_bookkeeping() -> ObjectInfo {
    ObjectInfo {
        metadata_only: true,
        version_only: true,
        key_rotation: true,
        acc_time: moment(),
        legacy: true,
        version_purge_status_internal: text("arn=COMPLETE;"),
        replication_decision: text("arn=true;false;arn;"),
        num_versions: 3,
        successor_mod_time: moment(),
        checksum: vec![1, 2],
        inlined: true,
        data_blocks: 4,
        parity_blocks: 2,
        ..Default::default()
    }
}

fn part_info() -> PartInfo {
    PartInfo {
        part_number: 1,
        last_modified: moment(),
        e_tag: text("etag"),
        size: 10,
        actual_size: 20,
        checksum_crc32: text("a"),
        checksum_crc32_c: text("b"),
        checksum_sha1: text("c"),
        checksum_sha256: text("d"),
        checksum_crc64_nvme: text("e"),
    }
}

fn multipart_info() -> MultipartInfo {
    MultipartInfo { bucket: text("b"), object: text("o"), upload_id: text("u"), initiated: moment(), user_defined: HashMap::from([(text("k"), text("v"))]) }
}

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

// ---- the same types with their collections and options filled ----

fn tier_stats() -> TierStats {
    TierStats { total_size: 1, num_versions: 2, num_objects: 3 }
}

fn all_tier_stats() -> AllTierStats {
    AllTierStats { tiers: HashMap::from([(text("WARM"), tier_stats())]) }
}

fn usage_entry() -> DataUsageEntry {
    DataUsageEntry {
        children: [text("bucket/prefix")].into_iter().collect(),
        size: 1,
        objects: 2,
        versions: 3,
        delete_markers: 4,
        all_tier_stats: Some(Box::new(all_tier_stats())),
        compacted: true,
        ..Default::default()
    }
}

codec!(all_tier_stats_filled, AllTierStats, all_tier_stats());
codec!(tier_stats_filled, TierStats, tier_stats());
codec!(current_scanner_cycle_filled, CurrentScannerCycle, CurrentScannerCycle { current: 1, next: 2, started: moment(), cycle_completed: vec![moment(), moment()] });
codec!(data_usage_entry_filled, DataUsageEntry, usage_entry());
codec!(data_usage_cache_info_filled, DataUsageCacheInfo, DataUsageCacheInfo { name: text("bucket"), next_cycle: 2, last_update: moment(), skip_healing: true, ..Default::default() });
codec!(data_usage_cache_filled, DataUsageCache, DataUsageCache {
    info: DataUsageCacheInfo { name: text("bucket"), next_cycle: 2, last_update: moment(), skip_healing: true, ..Default::default() },
    cache: HashMap::from([(text("bucket"), usage_entry())]),
});

fn sma() -> SMA {
    SMA { buf: vec![1.0, 2.0], window: 2, idx: 1, c_avg: 1.5, prev_sma: 1.0, filled_buf: true }
}

fn xfer() -> XferStats {
    XferStats { curr: 1.0, avg: 2.0, peak: 3.0, n: 4, measure: None, sma: Some(sma()) }
}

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
