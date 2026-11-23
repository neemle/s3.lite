//! The pure decisions of a native restore: when a staged copy may be published, what the published and the taken-back entries
//! of a drive look like.
use crate::restore_stage::part_01_restore_owner_prefix::{
    check_stageable, distribution_covers, restore_owner_resource, restore_same_content,
};
use crate::restore_stage::part_02_restore_published::{KnownEntry, restore_published, restore_unrestored};
use s3lite_objects::restore_generation_key::RESTORE_FIELD_KEYS;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::Type;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::restore_attempt::RestoreError;
use s3lite_types::reloc::ilm::completed_restore_obj;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_types::cmd::FileInfo;
use std::collections::HashMap;
use std::collections::HashSet;
use s3lite_types::cmd::RESTORE_ATTEMPT_KEY;
use crate::cmd::RESTORE_INLINE_KEY;
use crate::cmd::RestorePublication;
use crate::cmd::RestoreStage;
use crate::cmd::RevisionKey;
use crate::cmd::file_info_revision;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use s3lite_types::cmd::{ErasureInfo, ObjectPartInfo};

const VERSION: &str = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f23";

fn staged_version() -> FileInfo {
    FileInfo {
        version_id: VERSION.to_string(),
        size: 30,
        transition_status: lifecycle::TRANSITION_COMPLETE.to_string(),
        transition_tier: "COLD".to_string(),
        transitioned_obj_name: "remote-name".to_string(),
        transition_version_id: "remote-version".to_string(),
        parts: vec![ObjectPartInfo { number: 1, size: 10, ..Default::default() }, ObjectPartInfo { number: 2, size: 20, ..Default::default() }],
        metadata: HashMap::from([("etag".to_string(), "abc".to_string())]),
        erasure: ErasureInfo { algorithm: "ReedSolomon".to_string(), data_blocks: 2, parity_blocks: 2, block_size: 1 << 20, distribution: vec![1, 2, 3, 4], ..Default::default() },
        ..Default::default()
    }
}

#[test]
fn the_same_version_read_twice_has_the_same_content() {
    assert!(restore_same_content(&staged_version(), &staged_version()));
}

#[test]
fn any_difference_in_the_bytes_or_their_layout_is_another_content() {
    let changes: Vec<(&str, Box<dyn Fn(&mut FileInfo)>)> = vec![
        ("version", Box::new(|file_info| file_info.version_id = "other".to_string())),
        ("delete marker", Box::new(|file_info| file_info.deleted = true)),
        ("modification time", Box::new(|file_info| file_info.mod_time = s3lite_time::Timestamp::now())),
        ("etag", Box::new(|file_info| drop(file_info.metadata.insert("etag".to_string(), "def".to_string())))),
        ("size", Box::new(|file_info| file_info.size = 31)),
        ("transition status", Box::new(|file_info| file_info.transition_status = String::new())),
        ("tier", Box::new(|file_info| file_info.transition_tier = "WARM".to_string())),
        ("remote name", Box::new(|file_info| file_info.transitioned_obj_name = "else".to_string())),
        ("remote version", Box::new(|file_info| file_info.transition_version_id = "else".to_string())),
        ("part count", Box::new(|file_info| drop(file_info.parts.pop()))),
        ("part number", Box::new(|file_info| file_info.parts[0].number = 7)),
        ("part size", Box::new(|file_info| file_info.parts[1].size = 21)),
        ("algorithm", Box::new(|file_info| file_info.erasure.algorithm = "other".to_string())),
        ("data blocks", Box::new(|file_info| file_info.erasure.data_blocks = 3)),
        ("parity blocks", Box::new(|file_info| file_info.erasure.parity_blocks = 1)),
        ("block size", Box::new(|file_info| file_info.erasure.block_size = 1 << 19)),
        ("distribution", Box::new(|file_info| file_info.erasure.distribution = vec![4, 3, 2, 1])),
    ];
    for (what, change) in changes {
        let mut changed = staged_version();
        change(&mut changed);
        assert!(!restore_same_content(&staged_version(), &changed), "{what} on the second read");
        assert!(!restore_same_content(&changed, &staged_version()), "{what} on the first read");
    }
}

#[test]
fn a_delete_marker_or_an_untransitioned_first_read_is_never_the_same_content() {
    let mut marker = staged_version();
    marker.deleted = true;
    assert!(!restore_same_content(&marker, &marker));
    let mut hot = staged_version();
    hot.transition_status = String::new();
    assert!(!restore_same_content(&hot, &hot));
}

#[test]
fn a_distribution_must_name_every_slot_of_the_set_once() {
    assert!(distribution_covers(&[3, 1, 4, 2], 4));
    for invalid in [vec![1, 2, 3], vec![1, 2, 3, 3], vec![0, 1, 2, 3], vec![1, 2, 3, 5], vec![1, 2, 3, 4, 5]] {
        assert!(!distribution_covers(&invalid, 4), "{invalid:?}");
    }
}

#[test]
fn only_a_complete_transition_with_matching_parts_and_layout_can_be_staged() {
    assert!(check_stageable(&staged_version(), 4, "b", "o").is_ok());
    let changes: Vec<Box<dyn Fn(&mut FileInfo)>> = vec![
        Box::new(|file_info| file_info.transition_status = String::new()),
        Box::new(|file_info| file_info.parts.clear()),
        Box::new(|file_info| file_info.size = 31),
        Box::new(|file_info| file_info.erasure.distribution = vec![1, 2, 3]),
    ];
    for change in changes {
        let mut changed = staged_version();
        change(&mut changed);
        let error = check_stageable(&changed, 4, "b", "o").unwrap_err();
        assert!(s3lite_errkit::find::<_, InvalidObjectState>(&error).is_some(), "{error:#}");
    }
    assert!(check_stageable(&staged_version(), 6, "b", "o").is_err(), "a set of another size");
}

#[test]
fn the_restore_lock_of_a_version_is_named_by_bucket_object_and_version() {
    assert_eq!(restore_owner_resource("b", "dir/o", ""), "restore/b/dir/o/null");
    assert_eq!(restore_owner_resource("b", "o", VERSION), format!("restore/b/o/{VERSION}"));
}

fn staged(request: bool) -> RestoreStage {
    RestoreStage {
        data_dir: "new-data-dir".to_string(),
        expiry: s3lite_time::Timestamp::now(),
        request,
        days: 3,
        date: "Mon, 02 Jan 2006 15:04:05 GMT".to_string(),
        ..Default::default()
    }
}

fn drive_entry() -> FileInfo {
    let mut entry = staged_version();
    entry.data_dir = "old-data-dir".to_string();
    entry.metadata.insert(xhttp::AMZ_RESTORE.to_string(), "ongoing-request=\"true\"".to_string());
    entry.metadata.insert(RESTORE_ATTEMPT_KEY.to_string(), "attempt".to_string());
    entry.metadata.insert(RESTORE_INLINE_KEY.to_string(), "true".to_string());
    entry.metadata.insert("x-amz-meta-kept".to_string(), "yes".to_string());
    entry
}

#[test]
fn a_published_entry_holds_the_staged_data_and_a_completed_status_with_the_request_it_was_posted_with() {
    let state = staged(true);
    let entry = restore_published(&drive_entry(), &drive_entry(), &state, 2);
    assert_eq!(entry.data_dir, "new-data-dir");
    assert_eq!(entry.erasure.index, 3);
    assert_eq!(entry.metadata.get(xhttp::AMZ_RESTORE).cloned(), Some(completed_restore_obj(state.expiry).string()));
    assert_eq!(entry.metadata.get(xhttp::AMZ_RESTORE_EXPIRY_DAYS).map(String::as_str), Some("3"));
    assert_eq!(entry.metadata.get(xhttp::AMZ_RESTORE_REQUEST_DATE), Some(&state.date));
    assert_eq!(entry.metadata.get("x-amz-meta-kept").map(String::as_str), Some("yes"));
    assert!(!entry.metadata.contains_key(RESTORE_ATTEMPT_KEY) && !entry.metadata.contains_key(RESTORE_INLINE_KEY));
}

#[test]
fn a_direct_restore_keeps_the_request_fields_the_version_already_has() {
    let mut authoritative = drive_entry();
    authoritative.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), "9".to_string());
    let entry = restore_published(&drive_entry(), &authoritative, &staged(false), 0);
    assert_eq!(entry.metadata.get(xhttp::AMZ_RESTORE_EXPIRY_DAYS).map(String::as_str), Some("9"));
    assert!(!entry.metadata.contains_key(xhttp::AMZ_RESTORE_REQUEST_DATE));
}

#[test]
fn the_entry_that_takes_a_publication_back_has_no_restore_fields_at_all() {
    let mut base = drive_entry();
    base.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), "3".to_string());
    let entry = restore_unrestored(&base, 1);
    assert_eq!(entry.erasure.index, 2);
    assert_eq!(entry.metadata.get("x-amz-meta-kept").map(String::as_str), Some("yes"));
    for key in RESTORE_FIELD_KEYS.iter().chain([&RESTORE_INLINE_KEY]) {
        assert!(!entry.metadata.contains_key(*key), "{key}");
    }
}

#[test]
fn the_revision_of_an_entry_changes_with_its_restore_status_and_not_with_a_copy() {
    let mut entry = drive_entry();
    entry.volume = "b".to_string();
    entry.name = "o".to_string();
    entry.data_dir = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f24".to_string();
    entry.mod_time = s3lite_time::Timestamp::now();
    let first = file_info_revision(&entry).unwrap();
    assert!(first == file_info_revision(&entry.clone()).unwrap());
    assert!(first != file_info_revision(&restore_unrestored(&entry, 0)).unwrap());
}

fn revision_of(marker: &str) -> RevisionKey {
    let mut entry = drive_entry();
    entry.volume = "b".to_string();
    entry.name = "o".to_string();
    entry.data_dir = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f24".to_string();
    entry.mod_time = s3lite_time::Timestamp(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap());
    entry.metadata.insert("x-amz-meta-marker".to_string(), marker.to_string());
    file_info_revision(&entry).expect("revision")
}

fn publication() -> RestorePublication {
    RestorePublication {
        before: vec![Some(revision_of("before-0")), None],
        any_before: HashSet::from([revision_of("before-0"), revision_of("before-1")]),
        published: HashSet::from([revision_of("published")]),
        conv_keys: HashSet::from([revision_of("converged")]),
        ..Default::default()
    }
}

#[test]
fn a_drive_may_hold_what_the_commit_wrote_what_a_convergence_wrote_or_what_it_held_before() {
    let known = publication();
    assert!(matches!(known.known_entry(&revision_of("published"), 0), Ok(KnownEntry::Published)));
    assert!(matches!(known.known_entry(&revision_of("converged"), 1), Ok(KnownEntry::Converged)));
    assert!(matches!(known.known_entry(&revision_of("before-0"), 0), Ok(KnownEntry::Before)));
}

#[test]
fn a_drive_without_an_entry_before_may_hold_the_entry_of_another_drive_and_nothing_else() {
    let known = publication();
    assert!(matches!(known.known_entry(&revision_of("before-1"), 1), Ok(KnownEntry::Before)));
    for (marker, slot) in [("before-1", 0), ("stranger", 0), ("stranger", 1)] {
        let error = known.known_entry(&revision_of(marker), slot).err().expect("unknown entry");
        assert!(s3lite_errkit::has(&error, &RestoreError::RestoreSuperseded), "{marker} on slot {slot}");
    }
}
