//! The behaviour of `FileInfo` and `ErasureInfo`: part bookkeeping, validity, quorums, the conversion to an `ObjectInfo`,
//! the markers kept in the metadata (tier free version, healing, data movement) and the storage REST parameters.
use crate::cmd::BLAKE2B512;
use crate::cmd::DEFAULT_BITROT_ALGORITHM;
use crate::cmd::erasure_metadata_impls::tier_refuses_delete_all;
use crate::cmd::meta_decrypter::NoDecrypter;
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::object_api_errors::InvalidRange;
use crate::cmd::storage_datatypes::{
    DiskMetrics, FileInfo, FileInfoVersions, RenameDataInlineHandlerParams, new_file_info,
    new_rename_data_inline_handler_params,
};
use crate::cmd::xl_storage_format_v1::{ChecksumInfo, ErasureInfo, ObjectPartInfo};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::bucket::lifecycle;
use crate::internal::crypto;
use crate::reloc::erasure::{ERASURE_ALGORITHM, TIER_FVID, X_SRV_DATA_MOV, X_SRV_HEALING};
use crate::reloc::misc::BLOCK_SIZE_V2;
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use crate::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::objnames::GLOBAL_DIR_SUFFIX;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn moment(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(seconds, 0)
}

fn metadata(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn part(number: usize, size: i64) -> ObjectPartInfo {
    ObjectPartInfo { number, size, actual_size: size, ..Default::default() }
}

fn erasure(data_blocks: usize, parity_blocks: usize) -> ErasureInfo {
    ErasureInfo {
        algorithm: "ReedSolomon".into(),
        data_blocks,
        parity_blocks,
        block_size: 100,
        index: 1,
        distribution: (1..=data_blocks + parity_blocks).collect(),
        ..Default::default()
    }
}

fn file_info_with(erasure: ErasureInfo) -> FileInfo {
    FileInfo { erasure, ..Default::default() }
}

// ---- parts ----

#[test]
fn a_part_is_inserted_in_order_and_a_part_with_the_same_number_is_replaced() {
    let mut file_info = FileInfo::default();
    file_info.add_object_part_info(part(3, 30));
    file_info.add_object_part_info(part(1, 10));
    file_info.add_object_part_info(part(2, 20));
    assert_eq!(file_info.parts.iter().map(|part| part.number).collect::<Vec<_>>(), vec![1, 2, 3]);
    file_info.add_object_part_info(part(2, 99));
    assert_eq!(file_info.parts.iter().map(|part| (part.number, part.size)).collect::<Vec<_>>(), vec![(1, 10), (2, 99), (3, 30)]);
}

#[test]
fn an_object_offset_maps_to_the_part_that_holds_it() {
    let file_info = FileInfo { parts: vec![part(1, 10), part(2, 20), part(3, 5)], ..Default::default() };
    let ctx = Ctx::background();
    assert_eq!(file_info.object_to_part_offset(&ctx, 0).unwrap(), (0, 0));
    assert_eq!(file_info.object_to_part_offset(&ctx, 9).unwrap(), (0, 9));
    assert_eq!(file_info.object_to_part_offset(&ctx, 10).unwrap(), (1, 0));
    assert_eq!(file_info.object_to_part_offset(&ctx, 34).unwrap(), (2, 4));
    let error = file_info.object_to_part_offset(&ctx, 35).unwrap_err();
    assert_eq!(error.to_string(), InvalidRange::default().to_string());
    assert!(error.downcast_ref::<InvalidRange>().is_some());
}

#[test]
fn a_negative_part_size_is_never_legitimate() {
    assert!(!FileInfo::default().has_negative_part_size());
    assert!(!FileInfo { parts: vec![part(1, 0), part(2, 7)], ..Default::default() }.has_negative_part_size());
    assert!(FileInfo { parts: vec![part(1, 7), part(2, -1)], ..Default::default() }.has_negative_part_size());
}

// ---- validity and quorum ----

#[test]
fn the_erasure_layout_of_a_version_is_valid_only_when_data_covers_parity_and_the_distribution_fits() {
    assert!(file_info_with(erasure(4, 2)).is_valid());
    assert!(file_info_with(erasure(2, 2)).is_valid());
    assert!(!file_info_with(erasure(2, 4)).is_valid(), "parity above data");
    assert!(!file_info_with(erasure(0, 0)).is_valid(), "no data blocks");
    let mut no_index = erasure(4, 2);
    no_index.index = 0;
    assert!(!file_info_with(no_index).is_valid());
    let mut index_beyond = erasure(4, 2);
    index_beyond.index = 7;
    assert!(!file_info_with(index_beyond).is_valid());
    let mut short_distribution = erasure(4, 2);
    short_distribution.distribution.pop();
    assert!(!file_info_with(short_distribution).is_valid());
    assert!(FileInfo { deleted: true, ..Default::default() }.is_valid(), "a delete marker has no erasure layout to check");
}

#[test]
fn the_quorums_follow_the_data_blocks_and_a_delete_marker_uses_the_default() {
    let striped = file_info_with(erasure(4, 2));
    assert_eq!((striped.read_quorum(3), striped.write_quorum(3)), (4, 4));
    let mirrored = file_info_with(erasure(3, 3));
    assert_eq!((mirrored.read_quorum(2), mirrored.write_quorum(2)), (3, 4), "equal halves need one more drive to write");
    let marker = FileInfo { deleted: true, ..file_info_with(erasure(4, 2)) };
    assert_eq!((marker.read_quorum(3), marker.write_quorum(5)), (3, 5));
}

#[test]
fn the_shard_sizes_follow_the_block_size_and_the_data_blocks() {
    let layout = erasure(4, 2);
    assert_eq!(layout.shard_size(), 25);
    assert_eq!(layout.shard_file_size(0), 0);
    assert_eq!(layout.shard_file_size(-1), -1);
    assert_eq!(layout.shard_file_size(100), 25);
    assert_eq!(layout.shard_file_size(250), 2 * 25 + 13, "the last block of 50 bytes needs 13 bytes on each of 4 drives");
    let zero_block = ErasureInfo { block_size: 0, ..erasure(4, 2) };
    assert_eq!(zero_block.shard_file_size(10), 0, "metadata from the wire may be zero valued");
    let no_data = ErasureInfo { data_blocks: 0, ..erasure(4, 2) };
    assert_eq!(no_data.shard_file_size(10), 0);
}

#[test]
fn the_checksum_of_a_part_is_found_by_its_number_or_defaults_to_the_bitrot_algorithm() {
    let mut layout = erasure(4, 2);
    layout.checksums = vec![ChecksumInfo { part_number: 2, algorithm: BLAKE2B512, hash: vec![9, 9] }];
    let found = layout.get_checksum_info(2);
    assert_eq!((found.part_number, found.algorithm, found.hash), (2, BLAKE2B512, vec![9, 9]));
    let missing = layout.get_checksum_info(1);
    assert_eq!((missing.algorithm, missing.hash.is_empty()), (DEFAULT_BITROT_ALGORITHM, true));
}

// ---- comparison and copies ----

fn sealed(key: &str) -> HashMap<String, String> {
    metadata(&[(key, "sealed")])
}

#[test]
fn two_versions_are_equal_only_when_their_encryption_compression_transition_time_and_layout_agree() {
    let base = FileInfo { mod_time: moment(10), erasure: erasure(4, 2), ..Default::default() };
    assert!(base.equals(&base.clone()));

    let encrypted = FileInfo { metadata: sealed(crypto::META_SEALED_KEY_S3), ..base.clone() };
    assert!(!base.equals(&encrypted) && !encrypted.equals(&base));
    let other_encryption = FileInfo { metadata: sealed(crypto::META_SEALED_KEY_SSEC), ..base.clone() };
    assert!(!encrypted.equals(&other_encryption), "the encryption type counts");
    assert!(encrypted.equals(&FileInfo { metadata: sealed(crypto::META_SEALED_KEY_S3), ..base.clone() }));

    let compressed = FileInfo { metadata: metadata(&[(&format!("{}compression", RESERVED_METADATA_PREFIX), "x")]), ..base.clone() };
    assert!(compressed.is_compressed() && !base.is_compressed());
    assert!(!base.equals(&compressed));

    for (name, changed) in [
        ("status", FileInfo { transition_status: "complete".into(), ..base.clone() }),
        ("tier", FileInfo { transition_tier: "COLD".into(), ..base.clone() }),
        ("remote name", FileInfo { transitioned_obj_name: "remote".into(), ..base.clone() }),
        ("remote version", FileInfo { transition_version_id: "rv".into(), ..base.clone() }),
        ("mod time", FileInfo { mod_time: moment(11), ..base.clone() }),
        ("layout", FileInfo { erasure: erasure(2, 2), ..base.clone() }),
    ] {
        assert!(!base.equals(&changed), "{name}");
    }
}

#[test]
fn a_shallow_copy_keeps_only_what_the_read_repair_check_needs() {
    let full = FileInfo {
        volume: "bucket".into(),
        name: "object".into(),
        version_id: "v1".into(),
        deleted: true,
        erasure: erasure(4, 2),
        size: 77,
        metadata: metadata(&[("k", "v")]),
        parts: vec![part(1, 1)],
        mod_time: moment(3),
        ..Default::default()
    };
    let copy = full.shallow_copy();
    assert_eq!((copy.volume.as_str(), copy.name.as_str(), copy.version_id.as_str(), copy.deleted), ("bucket", "object", "v1", true));
    assert!(copy.erasure.equal(&full.erasure));
    assert_eq!(copy.size, 0);
    assert!(copy.metadata.is_empty() && copy.parts.is_empty());
}

#[test]
fn a_new_file_info_holds_a_fresh_erasure_layout_for_the_object() {
    let file_info = new_file_info("photos/cat.png", 4, 2);
    assert_eq!((file_info.erasure.data_blocks, file_info.erasure.parity_blocks), (4, 2));
    assert_eq!(file_info.erasure.algorithm, ERASURE_ALGORITHM);
    assert_eq!(file_info.erasure.block_size, BLOCK_SIZE_V2);
    let mut distribution = file_info.erasure.distribution.clone();
    distribution.sort_unstable();
    assert_eq!(distribution, vec![1, 2, 3, 4, 5, 6], "every drive position is used once");
    assert_eq!(file_info.erasure.distribution, new_file_info("photos/cat.png", 4, 2).erasure.distribution, "the order depends on the name only");
}

#[test]
fn the_inline_flag_is_a_marker_in_the_metadata_that_a_tiered_version_ignores() {
    let mut file_info = FileInfo::default();
    assert!(!file_info.inline_data());
    file_info.set_inline_data();
    assert!(file_info.inline_data());
    file_info.transition_status = lifecycle::TRANSITION_COMPLETE.to_string();
    assert!(file_info.is_remote());
    assert!(!file_info.inline_data(), "the data of a transitioned version is not in xl.meta any more");
}

#[test]
fn a_version_is_remote_until_a_restore_puts_its_data_back_on_disk() {
    let mut file_info = FileInfo::default();
    assert!(!file_info.is_remote());
    file_info.transition_status = lifecycle::TRANSITION_COMPLETE.to_string();
    assert!(file_info.is_remote());
    file_info.metadata = metadata(&[("x-amz-restore", "ongoing-request=\"false\", expiry-date=\"Fri, 21 Dec 2999 00:00:00 GMT\"")]);
    assert!(!file_info.is_remote());
}

// ---- markers in the metadata ----

#[test]
fn the_tier_free_version_markers_live_in_the_reserved_metadata() {
    let mut file_info = FileInfo::default();
    assert!(!file_info.tier_free_version() && !file_info.skip_tier_free_version());
    assert_eq!(file_info.tier_free_version_id(), "");
    file_info.set_tier_free_version_id("fv-1");
    file_info.set_tier_free_version();
    file_info.set_skip_tier_free_version();
    assert!(file_info.tier_free_version() && file_info.skip_tier_free_version());
    assert_eq!(file_info.tier_free_version_id(), "fv-1");
    assert_eq!(file_info.metadata[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FVID)], "fv-1");
}

#[test]
fn a_version_tells_whether_it_is_healed_or_moved_by_its_markers() {
    let mut file_info = FileInfo::default();
    assert!(!file_info.healing() && !file_info.data_mov());
    file_info.set_healing();
    file_info.set_data_mov();
    assert!(file_info.healing() && file_info.data_mov());
    assert_eq!((file_info.metadata[&*X_SRV_HEALING].as_str(), file_info.metadata[&*X_SRV_DATA_MOV].as_str()), ("true", "true"));
}

#[test]
fn a_restore_request_is_a_version_whose_restore_header_is_not_ongoing() {
    let restore = |header: &str| FileInfo { metadata: metadata(&[("x-amz-restore", header)]), ..Default::default() };
    assert!(!FileInfo::default().is_restore_obj_req());
    assert!(!restore("ongoing-request=\"true\"").is_restore_obj_req());
    assert!(!restore("garbage").is_restore_obj_req());
    assert!(restore("ongoing-request=\"false\", expiry-date=\"Fri, 21 Dec 2999 00:00:00 GMT\"").is_restore_obj_req());
}

#[test]
fn a_tiered_version_refuses_the_purge_of_its_key_unless_it_is_a_free_version() {
    let mut file_info = FileInfo::default();
    assert!(!file_info.delete_all_tier_refuses());
    file_info.transition_tier = "COLD".into();
    assert!(file_info.delete_all_tier_refuses());
    file_info.set_tier_free_version();
    assert!(!file_info.delete_all_tier_refuses());
    assert!(tier_refuses_delete_all(false, "complete", "", ""));
    assert!(tier_refuses_delete_all(false, "", "", "remote"));
    assert!(!tier_refuses_delete_all(true, "complete", "COLD", "remote"));
}

#[test]
fn the_replication_statuses_of_a_version_are_the_composite_of_its_targets() {
    let mut file_info = FileInfo::default();
    assert_eq!(file_info.replication_status().0, "");
    assert_eq!(file_info.delete_marker_replication_status().0, "");
    file_info.replication_state.replication_status_internal = "arn1=COMPLETED;arn2=FAILED;".into();
    file_info.replication_state.targets = crate::reloc::replication::replication_statuses_map("arn1=COMPLETED;arn2=FAILED;");
    file_info.replication_state.version_purge_status_internal = "arn1=PENDING;".into();
    file_info.replication_state.purge_targets = crate::reloc::replication::version_purge_statuses_map("arn1=PENDING;");
    assert_eq!(file_info.replication_status().0, "FAILED");
    assert_eq!(file_info.version_purge_status().0, "PENDING");
    assert_eq!(file_info.delete_marker_replication_status().0, "", "only a delete marker has a delete marker status");
    file_info.deleted = true;
    assert_eq!(file_info.delete_marker_replication_status().0, "FAILED");
}

// ---- the conversion to an object ----

fn stored_version() -> FileInfo {
    FileInfo {
        volume: "bucket".into(),
        name: "dir/object".into(),
        version_id: "".into(),
        is_latest: true,
        size: 42,
        mod_time: moment(1_700_000_000),
        successor_mod_time: moment(1_700_000_100),
        num_versions: 3,
        xlv1: true,
        erasure: erasure(4, 2),
        parts: vec![part(1, 42)],
        metadata: metadata(&[
            ("content-type", "text/plain"),
            ("content-encoding", "gzip"),
            ("cache-control", "no-cache"),
            ("etag", "abc123"),
            ("expires", "Tue, 14 Nov 2023 22:13:20 GMT"),
            ("X-Amz-Tagging", "k=v"),
            ("user-key", "user-value"),
        ]),
        ..Default::default()
    }
}

#[test]
fn a_version_converts_to_the_object_a_client_sees_with_layout_and_times() {
    let object_info = stored_version().to_object_info(&NoDecrypter, "bucket", "dir/object", false);
    assert_eq!((object_info.bucket.as_str(), object_info.name.as_str(), object_info.is_dir), ("bucket", "dir/object", false));
    assert_eq!((object_info.data_blocks, object_info.parity_blocks, object_info.size), (4, 2, 42));
    assert_eq!((object_info.is_latest, object_info.delete_marker, object_info.legacy, object_info.num_versions), (true, false, true, 3));
    assert_eq!((object_info.mod_time, object_info.successor_mod_time), (moment(1_700_000_000), moment(1_700_000_100)));
    assert_eq!(object_info.version_id, "", "an unversioned bucket has no version ids");
}

#[test]
fn a_converted_version_carries_its_headers_tags_and_parts() {
    let object_info = stored_version().to_object_info(&NoDecrypter, "bucket", "dir/object", false);
    assert_eq!((object_info.content_type.as_str(), object_info.content_encoding.as_str(), object_info.cache_control.as_str()), ("text/plain", "gzip", "no-cache"));
    assert_eq!((object_info.e_tag.as_str(), object_info.user_tags.as_str()), ("abc123", "k=v"));
    assert_eq!(object_info.expires, moment(1_700_000_000));
    assert_eq!(object_info.storage_class, "STANDARD");
    assert_eq!(object_info.user_defined, metadata(&[("content-type", "text/plain"), ("content-encoding", "gzip"), ("cache-control", "no-cache"), ("user-key", "user-value")]));
    assert_eq!(object_info.parts.len(), 1);
    assert!(!object_info.inlined && object_info.checksum.is_empty());
    assert!(!object_info.transitioned_object.free_version);
}

#[test]
fn a_directory_object_and_a_null_version_are_named_the_way_the_client_asked() {
    let file_info = FileInfo { versioned: true, ..FileInfo::default() };
    let object_info = file_info.to_object_info(&NoDecrypter, "b", &format!("photos{}", GLOBAL_DIR_SUFFIX), true);
    assert_eq!((object_info.name.as_str(), object_info.is_dir), ("photos/", true));
    assert_eq!(object_info.version_id, NULL_VERSION_ID, "a versioned bucket names the empty version null");
    let kept = FileInfo { version_id: "v9".into(), ..FileInfo::default() }.to_object_info(&NoDecrypter, "b", "o", true);
    assert_eq!(kept.version_id, "v9");
}

#[test]
fn the_storage_class_of_an_object_is_its_tier_or_its_stored_class_or_the_default() {
    let class = |file_info: FileInfo| file_info.to_object_info(&NoDecrypter, "b", "o", false).storage_class;
    assert_eq!(class(FileInfo::default()), "STANDARD");
    assert_eq!(class(FileInfo { metadata: metadata(&[("x-amz-storage-class", "REDUCED_REDUNDANCY")]), ..Default::default() }), "REDUCED_REDUNDANCY");
    assert_eq!(class(FileInfo { transition_tier: "COLD".into(), metadata: metadata(&[("x-amz-storage-class", "REDUCED_REDUNDANCY")]), ..Default::default() }), "COLD");
}

#[test]
fn an_expires_header_that_is_not_a_date_leaves_the_expiry_unset() {
    let object_info = FileInfo { metadata: metadata(&[("expires", "tomorrow")]), ..Default::default() }.to_object_info(&NoDecrypter, "b", "o", false);
    assert_eq!(object_info.expires, ObjectInfo::default().expires);
}

#[test]
fn the_replication_state_and_the_transition_of_a_version_reach_its_object() {
    let mut file_info = FileInfo {
        transition_status: "complete".into(),
        transitioned_obj_name: "remote-name".into(),
        transition_version_id: "remote-version".into(),
        transition_tier: "COLD".into(),
        ..Default::default()
    };
    file_info.set_tier_free_version();
    file_info.replication_state.replication_status_internal = "arn=FAILED;".into();
    file_info.replication_state.targets = crate::reloc::replication::replication_statuses_map("arn=FAILED;");
    file_info.replication_state.version_purge_status_internal = "arn=PENDING;".into();
    file_info.replication_state.purge_targets = crate::reloc::replication::version_purge_statuses_map("arn=PENDING;");
    let object_info = file_info.to_object_info(&NoDecrypter, "b", "o", false);
    assert_eq!(object_info.replication_status_internal, "arn=FAILED;");
    assert_eq!(object_info.replication_status.0, "FAILED");
    assert_eq!((object_info.version_purge_status_internal.as_str(), object_info.version_purge_status.0.as_str()), ("arn=PENDING;", "PENDING"));
    let transitioned = object_info.transitioned_object;
    assert_eq!((transitioned.name.as_str(), transitioned.version_id.as_str(), transitioned.status.as_str(), transitioned.tier.as_str()), ("remote-name", "remote-version", "complete", "COLD"));
    assert!(transitioned.free_version);
}

#[test]
fn a_replica_is_recognised_by_the_replication_status_header_when_no_status_is_recorded() {
    let replica = FileInfo { metadata: metadata(&[("X-Amz-Replication-Status", "REPLICA")]), ..Default::default() };
    assert_eq!(replica.to_object_info(&NoDecrypter, "b", "o", false).replication_status.0, "REPLICA");
    let other = FileInfo { metadata: metadata(&[("X-Amz-Replication-Status", "COMPLETED")]), ..Default::default() };
    assert_eq!(other.to_object_info(&NoDecrypter, "b", "o", false).replication_status.0, "", "only the replica value is taken from the header");
    let mut recorded = FileInfo { metadata: metadata(&[("X-Amz-Replication-Status", "REPLICA")]), ..Default::default() };
    recorded.replication_state.replication_status_internal = "COMPLETED".into();
    assert_eq!(recorded.to_object_info(&NoDecrypter, "b", "o", false).replication_status.0, "COMPLETED", "a recorded status wins");
}

#[test]
fn the_restore_status_of_a_version_reaches_its_object_when_the_header_parses() {
    let restored = FileInfo { metadata: metadata(&[("x-amz-restore", "ongoing-request=\"false\", expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT\"")]), ..Default::default() };
    let object_info = restored.to_object_info(&NoDecrypter, "b", "o", false);
    assert!(!object_info.restore_ongoing);
    assert_eq!(object_info.restore_expires, moment(1_356_048_000));
    let ongoing = FileInfo { metadata: metadata(&[("x-amz-restore", "ongoing-request=\"true\"")]), ..Default::default() };
    assert!(ongoing.to_object_info(&NoDecrypter, "b", "o", false).restore_ongoing);
    let malformed = FileInfo { metadata: metadata(&[("x-amz-restore", "nonsense")]), ..Default::default() };
    assert!(!malformed.to_object_info(&NoDecrypter, "b", "o", false).restore_ongoing);
}

#[test]
fn the_inline_flag_and_the_checksum_of_a_version_reach_its_object() {
    let mut file_info = FileInfo { checksum: Some(vec![1, 2, 3]), ..Default::default() };
    file_info.set_inline_data();
    let object_info = file_info.to_object_info(&NoDecrypter, "b", "o", false);
    assert!(object_info.inlined);
    assert_eq!(object_info.checksum, vec![1, 2, 3]);
}

// ---- storage REST parameters and listings ----

#[test]
fn a_version_is_found_by_its_id_and_the_null_version_by_the_empty_one() {
    let version = |version_id: &str| FileInfo { version_id: version_id.into(), ..Default::default() };
    let versions = FileInfoVersions { versions: vec![version("v3"), version(""), version("v1")], ..Default::default() };
    assert_eq!(versions.find_version_index("v1"), 2);
    assert_eq!(versions.find_version_index("v3"), 0);
    assert_eq!(versions.find_version_index(NULL_VERSION_ID), 1);
    assert_eq!(versions.find_version_index("missing"), -1);
    assert_eq!(versions.find_version_index(""), -1, "an empty request names no version");
}

#[test]
fn the_waiting_count_of_a_drive_is_sent_only_when_there_is_one() {
    let idle = serde_json::to_value(DiskMetrics::default()).unwrap();
    assert!(idle.get("totalWaiting").is_none() && idle.get("apiCalls").is_none());
    let busy = serde_json::to_value(DiskMetrics { total_waiting: 3, ..Default::default() }).unwrap();
    assert_eq!(busy["totalWaiting"], 3);
}

#[test]
fn the_buffer_of_an_inline_rename_is_recycled_only_when_it_is_big_enough() {
    let fresh = new_rename_data_inline_handler_params();
    assert_eq!(fresh.rename_data_handler_params.fi.data.as_deref(), Some(&[][..]));

    let mut big = RenameDataInlineHandlerParams::default();
    big.rename_data_handler_params.fi.data = Some(Vec::with_capacity(crate::internal::ioutil::SMALL_BLOCK));
    big.recycle();
    assert!(big.rename_data_handler_params.fi.data.is_none(), "the buffer went back to the pool");

    let mut small = RenameDataInlineHandlerParams::default();
    small.rename_data_handler_params.fi.data = Some(vec![1, 2, 3]);
    small.recycle();
    assert_eq!(small.rename_data_handler_params.fi.data, Some(vec![1, 2, 3]), "a small buffer is left alone");

    let mut none = RenameDataInlineHandlerParams::default();
    none.recycle();
    assert!(none.rename_data_handler_params.fi.data.is_none());
}
