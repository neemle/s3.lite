use crate::cmd::{BLAKE2B512, DEFAULT_BITROT_ALGORITHM};
use crate::cmd::erasure_metadata_impls::tier_refuses_delete_all;
use crate::cmd::meta_decrypter::NoDecrypter;
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::object_api_errors::InvalidRange;
use crate::cmd::storage_datatypes::{
    DiskMetrics, FileInfo, FileInfoVersions, RenameDataInlineHandlerParams, new_file_info,
    new_rename_data_inline_handler_params,
};
use crate::cmd::xl_storage_format_v1::{ChecksumInfo, ErasureInfo, ObjectPartInfo};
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
use crate::file_info_tests::part_version::{erasure, metadata, moment, part};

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
