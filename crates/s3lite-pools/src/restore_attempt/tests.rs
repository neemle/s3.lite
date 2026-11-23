//! Which restore attempt owns a generation of a version, what heal may copy of a restore status and what makes two entries
//! of a version differ in their restore fields only.
use s3lite_ctx::Ctx;
use s3lite_objects::restore_generation_key::{
    RestoreAttemptGeneration, restore_fields_of, restore_heal_meta, restore_neutral_revision,
    sleep_unless_cancelled,
};
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AppState, Type};
use s3lite_service_core::cmd::pools_types::RESTORE_PUBLICATION_DELAYS;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::restore_attempt::RESTORE_RECOVERY_DELAYS;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use std::time::Duration;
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
use s3lite_types::cmd::RESTORE_ATTEMPT_KEY;
use s3lite_types::cmd::RestoreAttempt;
use crate::cmd::RestoreGeneration;
use s3lite_types::cmd::XlMetaV2;
use s3lite_types::cmd::XlMetaV2ShallowVersion;
use s3lite_types::cmd::new_restore_attempt;
use s3lite_types::reloc::ilm::ongoing_restore_obj;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use s3lite_types::cmd::{ErasureInfo, ObjectPartInfo};

const VERSION: &str = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f23";

fn transitioned_version() -> FileInfo {
    FileInfo {
        volume: "b".to_string(),
        name: "o".to_string(),
        version_id: VERSION.to_string(),
        size: 10,
        mod_time: s3lite_time::Timestamp::now(),
        data_dir: "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f24".to_string(),
        transition_status: lifecycle::TRANSITION_COMPLETE.to_string(),
        parts: vec![ObjectPartInfo { number: 1, size: 10, ..Default::default() }],
        metadata: HashMap::from([("etag".to_string(), "abc".to_string())]),
        erasure: ErasureInfo { algorithm: "ReedSolomon".to_string(), data_blocks: 2, parity_blocks: 2, block_size: 1 << 20, index: 1, distribution: vec![1, 2, 3, 4], ..Default::default() },
        ..Default::default()
    }
}

fn with_restore_fields(mut file_info: FileInfo, attempt_id: &str) -> FileInfo {
    file_info.metadata.insert(xhttp::AMZ_RESTORE.to_string(), ongoing_restore_obj().string());
    file_info.metadata.insert(RESTORE_ATTEMPT_KEY.to_string(), attempt_id.to_string());
    file_info
}

fn attempt_for(file_info: &FileInfo) -> RestoreAttempt {
    new_restore_attempt(&file_info.to_object_info(&s3lite_types::cmd::NoDecrypter, "b", "o", false))
}

fn generation(file_info: FileInfo, split: bool, ongoing: &[&str]) -> RestoreGeneration {
    RestoreGeneration { fi: file_info, split, ongoing: ongoing.iter().map(|id| (id.to_string(), true)).collect(), ..Default::default() }
}

#[test]
fn an_attempt_owns_a_generation_that_shows_its_marker() {
    let hot = transitioned_version();
    let attempt = attempt_for(&hot);
    let marked = generation(with_restore_fields(hot.clone(), &attempt.id), false, &[]);
    assert!(attempt.owns_generation(&marked, "b", "o"));
    let unmarked = generation(hot.clone(), false, &[]);
    assert!(!attempt.owns_generation(&unmarked, "b", "o"));
    let other = generation(with_restore_fields(hot, "another-attempt"), false, &[]);
    assert!(!attempt.owns_generation(&other, "b", "o"));
}

#[test]
fn where_the_drives_disagree_an_attempt_owns_the_version_only_when_its_marker_is_the_only_one() {
    let hot = transitioned_version();
    let attempt = attempt_for(&hot);
    let id = attempt.id.clone();
    assert!(attempt.owns_generation(&generation(hot.clone(), true, &[&id]), "b", "o"));
    assert!(!attempt.owns_generation(&generation(hot.clone(), true, &[&id, "another-attempt"]), "b", "o"));
    assert!(!attempt.owns_generation(&generation(hot.clone(), true, &["another-attempt"]), "b", "o"));
    assert!(!attempt.owns_generation(&generation(hot.clone(), true, &[]), "b", "o"));
    let mut replaced = hot;
    replaced.size += 1;
    assert!(!attempt.owns_generation(&generation(replaced, true, &[&id]), "b", "o"));
}

fn fields_of(attempt_id: Option<&str>) -> FileInfo {
    let version = transitioned_version();
    attempt_id.map_or(version.clone(), |id| with_restore_fields(version, id))
}

#[test]
fn heal_copies_the_restore_fields_that_a_quorum_of_the_drives_holds() {
    let latest = transitioned_version();
    let metas: Vec<FileInfo> = vec![fields_of(Some("a")), fields_of(Some("a")), fields_of(Some("a")), fields_of(None)]
        .into_iter()
        .map(|mut meta| {
            meta.mod_time = latest.mod_time;
            meta
        })
        .collect();
    let (healed, error) = restore_heal_meta(&metas, latest, 3);
    assert!(error.is_none());
    assert_eq!(healed.metadata.get(RESTORE_ATTEMPT_KEY).map(String::as_str), Some("a"));
    assert!(healed.metadata.contains_key(xhttp::AMZ_RESTORE));
}

#[test]
fn heal_waits_while_no_set_of_restore_fields_has_a_quorum() {
    let latest = transitioned_version();
    let metas: Vec<FileInfo> = vec![fields_of(Some("a")), fields_of(Some("a")), fields_of(None), fields_of(None)]
        .into_iter()
        .map(|mut meta| {
            meta.mod_time = latest.mod_time;
            meta
        })
        .collect();
    let (unchanged, error) = restore_heal_meta(&metas, latest.clone(), 3);
    assert!(s3lite_errkit::has(&error.expect("waits"), &ErasureError::ReadQuorum));
    assert_eq!(unchanged.metadata, latest.metadata);
}

#[test]
fn heal_leaves_a_version_without_restore_fields_or_with_other_entries_alone() {
    let latest = transitioned_version();
    let mut plain = transitioned_version();
    plain.mod_time = latest.mod_time;
    let (healed, error) = restore_heal_meta(&[plain.clone(), plain], latest.clone(), 2);
    assert!(error.is_none() && healed.metadata == latest.metadata);
    let mut marker = with_restore_fields(transitioned_version(), "a");
    marker.deleted = true;
    let mut elsewhere = with_restore_fields(transitioned_version(), "a");
    elsewhere.mod_time = s3lite_time::Timestamp::default();
    let (healed, error) = restore_heal_meta(&[marker, elsewhere, FileInfo::default()], latest.clone(), 1);
    assert!(error.is_none() && healed.metadata == latest.metadata, "entries of other versions do not count");
}

fn shallow_of(file_info: &FileInfo) -> (XlMetaV2ShallowVersion, u8) {
    let mut written = XlMetaV2::default();
    written.add_version(file_info.clone()).unwrap();
    let buffer = written.append_to(Vec::new()).unwrap();
    let mut read = XlMetaV2::default();
    read.load(&buffer).unwrap();
    (read.versions[0].clone(), read.meta_v)
}

#[test]
fn two_entries_that_differ_in_their_restore_fields_only_have_the_same_neutral_revision() {
    let plain = transitioned_version();
    let mut restored = with_restore_fields(plain.clone(), "a");
    restored.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), "3".to_string());
    let ((plain_version, plain_format), (restored_version, restored_format)) = (shallow_of(&plain), shallow_of(&restored));
    let plain_key = restore_neutral_revision(&plain_version, plain_format).expect("an object version");
    let restored_key = restore_neutral_revision(&restored_version, restored_format).expect("an object version");
    assert!(plain_key == restored_key);
    let mut other = plain.clone();
    other.metadata.insert("x-amz-meta-other".to_string(), "1".to_string());
    let (other_version, other_format) = shallow_of(&other);
    assert!(restore_neutral_revision(&other_version, other_format).expect("an object version") != plain_key);
}

#[test]
fn an_entry_that_is_not_an_object_version_has_no_neutral_revision() {
    let mut marker = transitioned_version();
    marker.deleted = true;
    let (version, format) = shallow_of(&marker);
    assert!(restore_neutral_revision(&version, format).is_none());
    let (mut garbled, format) = shallow_of(&transitioned_version());
    garbled.meta = vec![0xc1];
    assert!(restore_neutral_revision(&garbled, format).is_none());
}

#[test]
fn the_fields_of_an_entry_are_told_apart_by_their_keys_and_values() {
    let (plain_key, plain_fields) = restore_fields_of(&transitioned_version());
    assert!(plain_key.is_empty() && plain_fields.is_empty());
    let (key_a, fields_a) = restore_fields_of(&with_restore_fields(transitioned_version(), "a"));
    let (key_b, _) = restore_fields_of(&with_restore_fields(transitioned_version(), "b"));
    assert!(key_a != key_b && fields_a.len() == 2);
}

#[tokio::test]
async fn a_retry_wait_ends_early_when_the_server_stops() {
    let running = Ctx::background().child();
    assert!(sleep_unless_cancelled(&running, Duration::from_millis(10)).await);
    let stopping = Ctx::background().child();
    let stop = stopping.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        stop.cancel();
    });
    assert!(!sleep_unless_cancelled(&stopping, Duration::from_secs(60)).await);
}

#[test]
fn a_restore_retries_with_the_default_schedule_until_a_node_changes_it() {
    let state = AppState::new();
    assert_eq!(*state.ilm.restore_recovery_delays.read(), *RESTORE_RECOVERY_DELAYS);
    assert_eq!(*state.ilm.restore_publication_delays.read(), *RESTORE_PUBLICATION_DELAYS);
}
