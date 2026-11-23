use crate::internal::http as xhttp;
use crate::cmd::VERSION_PURGE_STATUS_KEY;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object};
use crate::cmd::xl_storage_format_v2::{
    FileInfoRequest, LEGACY_TYPE, META_TIER_NAME, META_TIER_STATUS, OBJECT_TYPE, VersionType,
    XlMetaV2, XlMetaV2Version,
};
use crate::internal::bucket::replication;
use crate::reloc::erasure::{X_SRV_DATA_MOV, X_SRV_HEALING};
use crate::domain::types::RequestError;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, FREE_VERSION_ID, MARKER_VERSION, SECOND_DIR, SECOND_VERSION, ids,
    key, legacy_layout, legacy_object, marker, meta_of, object, request, stored_version,
    transitioned, version_bytes, with_free_version,
};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::xl_meta_edit_tests::constants::SECOND;
use crate::xl_meta_edit_tests::marker_version::{deletion, is, meta_text, tier_deletion, tiered_meta};

#[test]
fn a_completed_transition_keeps_the_version_and_drops_what_was_inline() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut change = transitioned(FIRST_VERSION, FIRST_DIR, 1_000);
    change.mod_time = Timestamp::from_secs_nanos(5_000, 0);
    assert_eq!(meta.delete_version(change).unwrap(), FIRST_DIR);
    assert_eq!(ids(&meta), [FIRST_VERSION]);
    assert_eq!(meta_text(&meta, 0, &META_TIER_STATUS).as_deref(), Some("complete"));
    assert_eq!(meta_text(&meta, 0, &META_TIER_NAME).as_deref(), Some("COLD"));
}

#[test]
fn a_transition_that_a_delete_marker_follows_adds_the_marker() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let change = FileInfo { deleted: true, ..transitioned(FIRST_VERSION, FIRST_DIR, 1_000) };
    meta.delete_version(change).unwrap();
    assert_eq!(ids(&meta).len(), 2, "the transitioned version and the marker");
}

#[test]
fn a_free_version_is_deleted_only_as_the_free_version_of_the_content_it_names() {
    let mut meta = tiered_meta();
    meta.delete_version(tier_deletion(FIRST_VERSION)).unwrap();

    let free_request = |tier: &str, object_name: &str, version: &str| {
        let mut file_info = FileInfo {
            transition_tier: tier.into(),
            transitioned_obj_name: object_name.into(),
            transition_version_id: version.into(),
            ..deletion(FREE_VERSION_ID)
        };
        file_info.set_tier_free_version();
        file_info
    };
    for wrong in [free_request("OTHER", "remote-object", "remote-version"), free_request("COLD", "other", "remote-version"), free_request("COLD", "remote-object", "other")] {
        let error = meta.delete_version(wrong).unwrap_err();
        assert!(is(&error, &StorageError::FileVersionNotFound), "{error:#}");
    }
    let mut not_free = free_request("COLD", "remote-object", "remote-version");
    not_free.version_id = SECOND_VERSION.into();
    assert!(is(&meta.delete_version(not_free).unwrap_err(), &StorageError::FileVersionNotFound), "an object is not a free version");
    let mut absent = free_request("COLD", "remote-object", "remote-version");
    absent.version_id = MARKER_VERSION.into();
    assert!(is(&meta.delete_version(absent).unwrap_err(), &StorageError::FileVersionNotFound));
    assert_eq!(ids(&meta), [SECOND_VERSION, FREE_VERSION_ID]);

    meta.delete_version(free_request("COLD", "remote-object", "remote-version")).unwrap();
    assert_eq!(ids(&meta), [SECOND_VERSION]);
}

#[test]
fn expiring_the_restored_copy_of_a_tiered_object_clears_the_restore_headers() {
    let mut meta = meta_of([transitioned(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut update = transitioned(FIRST_VERSION, FIRST_DIR, 1_000);
    update.metadata.insert(xhttp::AMZ_RESTORE.to_string(), "ongoing-change=\"false\", expiry-date=\"Fri, 21 Dec 2099 00:00:00 GMT\"".to_string());
    meta.update_object_version(update).unwrap();
    assert!(meta.to_file_info_for(&request(FIRST_VERSION)).unwrap().metadata.contains_key(xhttp::AMZ_RESTORE));

    let expire = FileInfo { expire_restored: true, ..deletion(FIRST_VERSION) };
    assert_eq!(meta.delete_version(expire.clone()).unwrap(), FIRST_DIR);
    assert!(!meta.to_file_info_for(&request(FIRST_VERSION)).unwrap().metadata.contains_key(xhttp::AMZ_RESTORE));

    // Another version with the data directory keeps it.
    let mut shared = meta_of([transitioned(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, FIRST_DIR, 2_000)]);
    assert_eq!(shared.delete_version(expire.clone()).unwrap(), "");

    // An object that did not transition has no cache, a missing version is an error.
    let mut plain = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), marker(MARKER_VERSION, 2_000)]);
    assert_eq!(plain.delete_version(expire.clone()).unwrap(), "");
    assert_eq!(plain.delete_version(FileInfo { expire_restored: true, ..deletion(MARKER_VERSION) }).unwrap(), "", "a marker has none");
    assert!(is(&plain.delete_version(FileInfo { expire_restored: true, ..deletion(SECOND_VERSION) }).unwrap_err(), &StorageError::FileVersionNotFound));
}

#[test]
fn the_metadata_of_an_object_version_is_updated_in_place() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object("", SECOND_DIR, 500)]);
    let mut update = FileInfo { version_id: FIRST_VERSION.into(), mod_time: Timestamp::from_secs_nanos(3_000, 0), ..Default::default() };
    update.metadata.insert("etag".to_string(), "changed".to_string());
    update.metadata.insert("added".to_string(), "new".to_string());
    update.metadata.insert(key("internal"), "secret".to_string());
    meta.update_object_version(update).unwrap();
    let read = meta.to_file_info_for(&request(FIRST_VERSION)).unwrap();
    assert_eq!((read.metadata["etag"].as_str(), read.metadata["added"].as_str()), ("changed", "new"));
    assert_eq!(read.metadata[&key("internal")], "secret");
    assert_eq!(read.mod_time.unix_nanos(), 3_000 * SECOND);

    // Without an id the null version is the one.
    let mut null_update = FileInfo::default();
    null_update.metadata.insert("added".to_string(), "to-null".to_string());
    meta.update_object_version(null_update).unwrap();
    let null = meta.to_file_info_for(&request("null")).unwrap();
    assert_eq!(null.metadata["added"], "to-null");
    assert_eq!(null.mod_time.unix_nanos(), 500 * SECOND, "no time given keeps the time");
}

#[test]
fn an_update_reaches_only_object_versions_that_exist() {
    let mut meta = meta_of([marker(MARKER_VERSION, 2_000), object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let update = |version: &str| FileInfo { version_id: version.into(), ..Default::default() };
    let error = meta.update_object_version(update(MARKER_VERSION)).unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::MethodNotAllowed), "{error:#}");
    assert!(is(&meta.update_object_version(update(SECOND_VERSION)).unwrap_err(), &StorageError::FileVersionNotFound));
    assert!(meta.update_object_version(update("not-a-uuid")).is_err());

    let mut legacy_meta = XlMetaV2::default();
    legacy_meta.load(&legacy_layout(&meta_of([object("", FIRST_DIR, 1_000)]), 2)).unwrap();
    let mut legacy_meta_with_type = legacy_meta.clone();
    legacy_meta_with_type.versions[0].header.type_ = LEGACY_TYPE;
    let error = legacy_meta_with_type.update_object_version(update("")).unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::MethodNotAllowed), "{error:#}");
}

#[test]
fn a_free_version_is_added_for_tiered_content_only() {
    let mut meta = tiered_meta();
    let mut change = FileInfo { version_id: FIRST_VERSION.into(), ..Default::default() };
    change.set_tier_free_version_id(FREE_VERSION_ID);
    meta.add_free_version(change.clone()).unwrap();
    assert_eq!(ids(&meta), [SECOND_VERSION, FREE_VERSION_ID, FIRST_VERSION].map(String::from));

    // No tiered content: nothing is added.
    let mut plain = meta_of([object(SECOND_VERSION, SECOND_DIR, 2_000)]);
    plain.add_free_version(FileInfo { version_id: SECOND_VERSION.into(), ..change.clone() }).unwrap();
    assert_eq!(plain.versions.len(), 1);
    // A version that is not there, or not an object.
    plain.add_free_version(FileInfo { version_id: MARKER_VERSION.into(), ..change.clone() }).unwrap();
    let mut with_marker = meta_of([marker(MARKER_VERSION, 2_000)]);
    with_marker.add_free_version(FileInfo { version_id: MARKER_VERSION.into(), ..change.clone() }).unwrap();
    assert_eq!(with_marker.versions.len(), 1);
    // The null version is named by an empty or a null id.
    let mut null = meta_of([FileInfo { transition_status: "complete".into(), ..object("", FIRST_DIR, 1_000) }]);
    null.add_free_version(FileInfo { version_id: "null".into(), ..change.clone() }).unwrap();
    assert_eq!(null.versions.len(), 2);
    assert!(meta_of([object("", FIRST_DIR, 1_000)]).add_free_version(FileInfo { version_id: String::new(), ..change }).is_ok());
    assert!(plain.add_free_version(FileInfo { version_id: "not-a-uuid".into(), ..Default::default() }).is_err());
}

#[test]
fn a_free_version_over_an_object_with_no_time_cannot_be_inserted() {
    let mut meta = tiered_meta();
    let mut version = stored_version(&meta, 1);
    version.object_v2.as_mut().unwrap().mod_time = 0;
    meta.versions[1].meta = version.encode_msg(Vec::new());
    let mut change = FileInfo { version_id: FIRST_VERSION.into(), ..Default::default() };
    change.set_tier_free_version_id(FREE_VERSION_ID);
    let error = meta.add_free_version(change).unwrap_err();
    assert_eq!(error.to_string(), "attempted to add invalid version");
}

#[test]
fn versions_share_a_data_directory_unless_the_data_is_inline_or_tiered() {
    let meta = meta_of([
        object(FIRST_VERSION, FIRST_DIR, 1_000),
        object(SECOND_VERSION, FIRST_DIR, 2_000),
        transitioned(MARKER_VERSION, FIRST_DIR, 3_000),
        marker(FREE_VERSION_ID, 4_000),
    ]);
    // The tiered version and the marker do not use the directory.
    assert_eq!(meta.shared_data_dir_count_str(FIRST_VERSION, FIRST_DIR), 1);
    assert_eq!(meta.shared_data_dir_count_str(SECOND_VERSION, FIRST_DIR), 1);
    assert_eq!(meta.shared_data_dir_count_str(FIRST_VERSION, SECOND_DIR), 0);
    assert_eq!(meta.shared_data_dir_count_str("not-a-uuid", FIRST_DIR), 0);
    assert_eq!(meta.shared_data_dir_count_str(FIRST_VERSION, "not-a-uuid"), 0);
    let null = meta_of([object("", FIRST_DIR, 1_000), object(FIRST_VERSION, FIRST_DIR, 500)]);
    assert_eq!(null.shared_data_dir_count_str("null", FIRST_DIR), 1);
    assert_eq!(null.shared_data_dir_count_str("", FIRST_DIR), 1);
}

#[test]
fn a_version_with_inline_or_undecodable_data_shares_no_directory() {
    let mut inline = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, FIRST_DIR, 2_000)]);
    inline.data.replace(FIRST_VERSION, &[1]);
    assert_eq!(inline.shared_data_dir_count_str(FIRST_VERSION, FIRST_DIR), 0, "inline data has no directory to share");
    assert_eq!(inline.shared_data_dir_count_str(SECOND_VERSION, FIRST_DIR), 1);

    let mut damaged = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, FIRST_DIR, 2_000)]);
    damaged.versions[0].meta = vec![0xc1];
    assert_eq!(damaged.shared_data_dir_count_str(FIRST_VERSION, FIRST_DIR), 0, "a version that does not decode shares nothing");
}

#[test]
fn a_free_version_is_skipped_by_the_latest_request_and_found_by_its_id_or_when_nothing_else_is_left() {
    let meta = with_free_version();
    let latest = meta.to_file_info_for(&request("")).unwrap();
    assert_eq!((latest.version_id.as_str(), latest.num_versions), (SECOND_VERSION, 2));
    let wanting_free = FileInfoRequest { incl_free_vers: true, ..request("") };
    let latest = meta.to_file_info_for(&wanting_free).unwrap();
    assert_eq!(latest.version_id, SECOND_VERSION, "free versions are the last resort");
    let free = meta.to_file_info_for(&request(FREE_VERSION_ID)).unwrap();
    assert!(free.tier_free_version());
    assert_eq!(meta.to_file_info_for(&request(FIRST_VERSION)).unwrap().num_versions, 2);

    let mut only_free = meta.clone();
    only_free.versions.retain(|version| version.header.free_version());
    assert!(is(&only_free.to_file_info_for(&request("")).unwrap_err(), &StorageError::FileNotFound));
    let last_resort = only_free.to_file_info_for(&wanting_free).unwrap();
    assert!(last_resort.tier_free_version() && last_resort.is_latest);
    assert_eq!(last_resort.version_id, FREE_VERSION_ID);

    // A free version that does not decode is not there.
    let mut damaged = only_free.clone();
    damaged.versions[0].meta = vec![0xc1];
    assert!(is(&damaged.to_file_info_for(&wanting_free).unwrap_err(), &StorageError::FileNotFound));
    // One that decodes to something that is no file info.
    let mut undecodable = only_free;
    undecodable.versions[0].meta = XlMetaV2Version::default().encode_msg(Vec::new());
    assert!(is(&undecodable.to_file_info_for(&wanting_free).unwrap_err(), &StorageError::FileNotFound));
}

#[test]
fn the_data_directories_and_inline_keys_of_every_version_are_listed() {
    let mut legacy = XlMetaV2::default();
    legacy.load_or_convert(&serde_json::to_vec(&legacy_object()).unwrap()).unwrap();
    assert_eq!(legacy.get_data_dirs().unwrap(), ["legacy"]);

    let mut broken_object = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    broken_object.versions[0].meta = XlMetaV2Version { type_: OBJECT_TYPE, ..Default::default() }.encode_msg(Vec::new());
    assert_eq!(broken_object.get_data_dirs().unwrap_err().to_string(), "obj.ObjectV2 unexpectedly nil");
    let mut broken_legacy = legacy;
    broken_legacy.versions[0].meta = XlMetaV2Version { type_: LEGACY_TYPE, ..Default::default() }.encode_msg(Vec::new());
    assert_eq!(broken_legacy.get_data_dirs().unwrap_err().to_string(), "obj.ObjectV1 unexpectedly nil");
    let mut garbage = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    garbage.versions[0].meta = vec![0xc1];
    assert!(garbage.get_data_dirs().is_err());
}

#[test]
fn an_object_of_no_size_is_stored_with_an_empty_inline_entry() {
    let mut empty = object(FIRST_VERSION, FIRST_DIR, 1_000);
    empty.size = 0;
    empty.parts.clear();
    let meta = meta_of([empty]);
    assert_eq!(meta.data.find(FIRST_VERSION), Some([].as_slice()));
    let sized = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    assert!(sized.data.is_empty(), "an object with data on the drives has no inline entry");
}
