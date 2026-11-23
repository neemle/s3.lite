use crate::cmd::HIGHWAY_HASH256_S;
use crate::cmd::bucket_stats::{
    BucketReplicationStat, BucketReplicationStats, BucketStats, BucketStatsMap, ReplQNodeStats,
    ReplicationLatency, ReplicationQueueStats,
};
use crate::cmd::object_api_datatypes::{
    BucketInfo, CompleteMultipartUpload, CompletePart, DeletedObjectInfo, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, PartInfo, ReplicateObjectInfo, TransitionedObject,
};
use crate::cmd::storage_datatypes::{
    BaseOptions, CheckPartsHandlerParams, CheckPartsResp, DeleteBulkReq, DeleteFileHandlerParams,
    DeleteOptions, DeleteVersionHandlerParams, DeleteVersionsErrsResp, DiskInfo, DiskInfoOptions,
    DiskMetrics, FileInfo, FileInfoVersions, FilesInfo, ListDirResult, LocalDiskIDs,
    MetadataHandlerParams, RawFileInfo, ReadAllHandlerParams, ReadPartsReq, ReadPartsResp,
    RenameDataHandlerParams, RenameDataInlineHandlerParams, RenameDataResp,
    RenameFileHandlerParams, RenameOptions, RenamePartHandlerParams, UpdateMetadataOpts, VolInfo,
    VolsInfo, WriteAllHandlerParams,
};
use crate::cmd::storage_datatypes_gen::{vols_info_marshal_msg, vols_info_unmarshal_msg};
use crate::cmd::xl_storage_format_v1::{ChecksumInfo, ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object};
use crate::cmd::xl_storage_format_v2::{XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2Version, XlMetaV2VersionHeader};
use crate::domain::types::batch_job_common_types::{
    BatchJobKV, BatchJobNotification, BatchJobRetry, BatchJobSize, BatchJobSizeFilter,
    BatchJobSnowball,
};
use crate::domain::types::last_minute::{AccElem, LastMinuteHistogram, LastMinuteLatency};
use crate::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, QStat, RStat, RTimedMetrics, ReplicateDecision,
    ReplicateTargetDecision, ReplicationLastHour, ReplicationLastMinute, ReplicationMRFStats,
    ReplicationState, ResyncDecision, ResyncTargetDecision, SMA, XferStats,
};
use crate::reloc::usage_cache::{
    AllTierStats, CurrentScannerCycle, DataUsageCache, DataUsageCacheInfo, DataUsageEntry,
    SizeHistogram, TierStats, VersionsHistogram,
};
use crate::codec_check_tests::{check_codec, codec};
use s3lite_time::Timestamp;
use std::collections::HashMap;

// ---- storage REST types ----

pub(crate) fn moment() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 123_456_789)
}

pub(crate) fn text(value: &str) -> String {
    value.to_string()
}

pub(crate) fn part() -> ObjectPartInfo {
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

pub(crate) fn erasure() -> ErasureInfo {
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

pub(crate) fn file_info() -> FileInfo {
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

pub(crate) fn delete_options() -> DeleteOptions {
    DeleteOptions { recursive: true, immediate: true, undo_write: true, old_data_dir: text("old"), ..Default::default() }
}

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

pub(crate) fn transitioned() -> TransitionedObject {
    TransitionedObject { name: text("n"), version_id: text("v"), tier: text("t"), free_version: true, status: text("complete") }
}

pub(crate) fn object_info() -> ObjectInfo {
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

pub(super) fn part_info() -> PartInfo {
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

pub(crate) fn multipart_info() -> MultipartInfo {
    MultipartInfo { bucket: text("b"), object: text("o"), upload_id: text("u"), initiated: moment(), user_defined: HashMap::from([(text("k"), text("v"))]) }
}

// ---- the same types with their collections and options filled ----

pub(crate) fn tier_stats() -> TierStats {
    TierStats { total_size: 1, num_versions: 2, num_objects: 3 }
}

pub(crate) fn all_tier_stats() -> AllTierStats {
    AllTierStats { tiers: HashMap::from([(text("WARM"), tier_stats())]) }
}

pub(crate) fn usage_entry() -> DataUsageEntry {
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

pub(crate) fn sma() -> SMA {
    SMA { buf: vec![1.0, 2.0], window: 2, idx: 1, c_avg: 1.5, prev_sma: 1.0, filled_buf: true }
}

pub(crate) fn xfer() -> XferStats {
    XferStats { curr: 1.0, avg: 2.0, peak: 3.0, n: 4, measure: None, sma: Some(sma()) }
}
