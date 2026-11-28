//! The pure decisions of a native restore: when a staged copy may be published, what the published and the taken-back entries
//! of a drive look like.
use crate::cmd::*;
use s3lite_types::cmd::FileInfo;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use s3lite_types::cmd::RESTORE_ATTEMPT_KEY;
use crate::cmd::RESTORE_INLINE_KEY;
use crate::cmd::RestorePublication;
use crate::cmd::RestoreStage;
use crate::cmd::RevisionKey;
use crate::cmd::file_info_revision;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ChecksumInfo, ErasureInfo, ObjectPartInfo};
use std::sync::Mutex;
use std::time::Duration;

#[path = "flow_tests.rs"]
mod flow_tests;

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
        ("modification time", Box::new(|file_info| file_info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0))),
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
fn strict_unit_same_content_uses_an_empty_default_for_missing_etag() {
    let mut first = staged_version();
    first.metadata.remove("etag");
    let mut second = staged_version();
    second.metadata.insert("etag".to_string(), String::new());
    second.metadata.insert("x-amz-meta-note".to_string(), "updated without changing bytes".to_string());
    assert!(restore_same_content(&first, &second));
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
        expiry: Timestamp::from_secs_nanos(2_000_000_000, 0),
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
fn publication_discards_inline_bytes_and_old_shard_checksums() {
    let mut base = drive_entry();
    base.data = Some(vec![1, 2, 3]);
    base.erasure.checksums.push(ChecksumInfo {
        part_number: 1,
        hash: vec![4, 5, 6],
        ..Default::default()
    });
    let mut authoritative = staged_version();
    authoritative.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), "7".to_string());
    authoritative.metadata.insert(xhttp::AMZ_RESTORE_REQUEST_DATE.to_string(), "authoritative date".to_string());
    let state = staged(false);

    let published = restore_published(&base, &authoritative, &state, 1);
    assert!(published.data.is_none());
    assert!(published.erasure.checksums.is_empty());
    assert_eq!(published.data_dir, state.data_dir);
    assert_eq!(published.erasure.index, 2);
    assert_eq!(published.parts.iter().map(|part| (part.number, part.size)).collect::<Vec<_>>(), [(1, 10), (2, 20)]);
    assert_eq!(published.metadata[xhttp::AMZ_RESTORE_EXPIRY_DAYS], "7");
    assert_eq!(published.metadata[xhttp::AMZ_RESTORE_REQUEST_DATE], "authoritative date");

    let unrestored = restore_unrestored(&base, 1);
    assert!(unrestored.data.is_none());
    assert_eq!(unrestored.erasure.checksums[0].hash, [4, 5, 6]);
    assert_eq!(unrestored.data_dir, "old-data-dir");
    assert!(!unrestored.metadata.contains_key(xhttp::AMZ_RESTORE));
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
    entry.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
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

#[test]
fn a_converged_revision_can_match_the_revision_that_was_present_before() {
    let mut known = publication();
    let unchanged = revision_of("before-0");
    known.conv_keys.insert(unchanged.clone());
    assert!(matches!(known.known_entry(&unchanged, 0), Ok(KnownEntry::Converged)));
    assert!(matches!(known.known_entry(&unchanged, 1), Ok(KnownEntry::Converged)));
}

#[test]
fn an_entry_that_cannot_be_written_has_no_revision() {
    let mut entry = FileInfo::default();
    entry.volume = "bucket".to_string();
    entry.name = "object".to_string();
    entry.version_id = "not-a-version-id".to_string();
    assert!(file_info_revision(&entry).is_err());
}

fn offline_restore_set() -> ErasureObjects {
    ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| vec![None; 4]),
        get_lockers: Arc::new(|| panic!("the test does not acquire locks")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

#[test]
fn commit_accepts_metadata_changes_but_rejects_replaced_content_with_the_object_identity() {
    let state = RestoreStage { fi: staged_version(), version_id: VERSION.to_string(), ..Default::default() };
    let placed: RestorePlacedFn = Arc::new(|_| Box::pin(async { Ok(()) }));
    let options = ObjectOptions::default();
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "dir/o" }, state: &state, options: &options, placed: &placed };
    let set = offline_restore_set();

    let mut generation = RestoreGeneration { fi: state.fi.clone(), ..Default::default() };
    generation.fi.metadata.insert("x-amz-meta-note".to_string(), "updated after staging".to_string());
    set.check_commit_allowed(&generation, &commit).unwrap();

    generation.fi.transition_version_id = "replacement".to_string();
    let error = set.check_commit_allowed(&generation, &commit).unwrap_err();
    let state_error = s3lite_errkit::find::<_, InvalidObjectState>(&error).expect("replaced content is no longer restorable");
    assert_eq!(state_error.bucket, "b");
    assert_eq!(state_error.object, "dir/o");
}

#[test]
fn publication_remembers_the_attempt_version_and_layout_and_starts_with_no_recorded_drives() {
    let mut state = RestoreStage { version_id: VERSION.to_string(), data_dir: "staged-data".to_string(), ..Default::default() };
    let placed: RestorePlacedFn = Arc::new(|_| Box::pin(async { Ok(()) }));
    let mut options = ObjectOptions::default();
    options.transition.attempt = Some(Arc::new(RestoreAttempt { id: "attempt-id".to_string(), version_id: VERSION.to_string(), ..Default::default() }));
    let generation = RestoreGeneration { fi: staged_version(), ..Default::default() };
    let set = offline_restore_set();
    let obj = ObjRef { bucket: "b", object: "dir/o" };
    let commit = RestoreCommit { obj, state: &state, options: &options, placed: &placed };
    let publication = set.new_publication(&commit, &generation, 4);

    assert_eq!(publication.bucket, "b");
    assert_eq!(publication.object, "dir/o");
    assert_eq!(publication.version_id, VERSION);
    assert_eq!(publication.uv, [0x6c, 0x1a, 0x2f, 0x64, 0x8f, 0x6e, 0x4b, 0xd2, 0x9b, 0x1e, 0x0c, 0x7a, 0x8d, 0x9e, 0x1f, 0x23]);
    assert_eq!(publication.data_dir, "staged-data");
    let attempt = publication.attempt.as_ref().unwrap();
    assert_eq!(attempt.id, "attempt-id");
    assert_eq!(attempt.version_id, VERSION);
    assert_eq!(publication.quorum, 3, "an even data/parity split requires the extra write");
    assert_eq!(publication.dist, [1, 2, 3, 4]);
    assert_eq!(publication.before.len(), 4);
    assert!(publication.before.iter().all(Option::is_none));
    assert_eq!(publication.conv.len(), 4);
    assert!(publication.any_before.is_empty() && publication.published.is_empty() && publication.conv_keys.is_empty());

    state.version_id = "null".to_string();
    options.transition.attempt = None;
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "dir/o" }, state: &state, options: &options, placed: &placed };
    let publication = set.new_publication(&commit, &generation, 4);
    assert_eq!(publication.version_id, "null");
    assert_eq!(publication.uv, [0; 16]);
    assert!(publication.attempt.is_none());
}

#[tokio::test]
async fn publication_records_offline_drive_revisions_in_shard_order_and_cannot_rename_to_them() {
    let mut entry = drive_entry();
    entry.volume = "b".to_string();
    entry.name = "o".to_string();
    entry.data_dir = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f24".to_string();
    entry.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    entry.erasure.distribution = vec![4, 2, 1, 3];
    let state = RestoreStage { fi: entry.clone(), version_id: VERSION.to_string(), staged: vec![true; 4], ..Default::default() };
    let generation = RestoreGeneration {
        fi: entry,
        disks: vec![None; 4],
        revs: vec![Some(revision_of("first drive")), None, Some(revision_of("third drive")), None],
        ..Default::default()
    };
    let placed: RestorePlacedFn = Arc::new(|_| Box::pin(async { Ok(()) }));
    let options = ObjectOptions::default();
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "o" }, state: &state, options: &options, placed: &placed };
    let set = offline_restore_set();
    let plan = set.plan_publication(&commit, &generation);

    assert_eq!(plan.publication.dist, [4, 2, 1, 3]);
    assert!(plan.publication.before[0].as_ref() == Some(&revision_of("third drive")));
    assert!(plan.publication.before[1].is_none());
    assert!(plan.publication.before[2].is_none());
    assert!(plan.publication.before[3].as_ref() == Some(&revision_of("first drive")));
    assert_eq!(plan.publication.any_before.len(), 2);
    assert!(plan.publication.published.is_empty());
    assert_eq!(plan.targets.len(), 4);
    assert!(plan.targets.iter().all(Option::is_none));
    for (slot, convergence) in plan.publication.conv.iter().enumerate() {
        assert_eq!(convergence.erasure.index as usize, slot + 1);
        assert!(!convergence.metadata.contains_key(RESTORE_ATTEMPT_KEY));
        assert!(plan.publication.conv_keys.contains(&file_info_revision(convergence).unwrap()));
    }

    let (errors, replaced) = set.rename_staged(&s3lite_ctx::Ctx::background(), &commit, &plan).await;
    assert_eq!(errors.len(), 4);
    assert!(errors.iter().all(|error| s3lite_errkit::has(error.as_ref().unwrap(), &StorageError::DiskNotFound)));
    assert_eq!(replaced, [""; 4]);
}

#[test]
fn abandoning_a_failed_attempt_clears_its_marker_unless_the_version_was_superseded() {
    let clears = Arc::new(AtomicUsize::new(0));
    let called = clears.clone();
    let hooks = RestoreHooks {
        lock: Arc::new(|_| panic!("abandoning delegates marker cleanup to its hook")),
        placed: Arc::new(|_| panic!("abandoning does not check placement")),
        clear: Arc::new(move || { called.fetch_add(1, Ordering::SeqCst); }),
    };

    let error = restore_abandon(anyhow::Error::new(RestoreError::RestoreSuperseded).context("during publish"), &hooks).unwrap_err();
    assert!(s3lite_errkit::has(&error, &RestoreError::RestoreSuperseded));
    assert_eq!(error.to_string(), "during publish");
    assert_eq!(clears.load(Ordering::SeqCst), 0);

    let error = restore_abandon(StorageError::FileNotFound.into(), &hooks).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
    assert_eq!(clears.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn staging_requires_a_request_and_an_authoritative_generation() {
    let set = offline_restore_set();
    let ctx = s3lite_ctx::Ctx::background();
    let options = ObjectOptions { version_id: VERSION.to_string(), ..Default::default() };
    let error = set.stage_restore(&ctx, "b", "dir/o", &options).await.err().expect("a missing restore request cannot be staged");
    assert_eq!(error.to_string(), RequestError::InvalidArgument.to_string());

    let mut options = options;
    options.transition.restore_request = Some(Arc::new(RestoreObjectRequest::default()));
    let error = set.stage_restore(&ctx, "b", "dir/o", &options).await.err().expect("offline drives have no readable generation");
    let quorum = s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).expect("restore read quorum error");
    assert_eq!(quorum.bucket, "b");
    assert_eq!(quorum.object, "dir/o");
}

#[tokio::test]
async fn staging_rejects_a_malformed_version_before_reading_drives() {
    let mut set = offline_restore_set();
    set.get_disks = Arc::new(|| panic!("a malformed version cannot address any drive entry"));
    let mut options = ObjectOptions { version_id: "invalid-version".to_string(), ..Default::default() };
    options.transition.restore_request = Some(Arc::new(RestoreObjectRequest::default()));

    let error = set.stage_restore(&Ctx::background(), "bucket", "dir/object", &options)
        .await.err().expect("malformed restore version");
    let missing = s3lite_errkit::find::<_, VersionNotFound>(&error).expect("version not found");
    assert_eq!(missing.bucket, "bucket");
    assert_eq!(missing.object, "dir/object");
    assert_eq!(missing.version_id, "invalid-version");
}

#[tokio::test]
async fn restore_version_clears_the_attempt_when_staging_fails_before_locking() {
    let mut set = offline_restore_set();
    set.get_disks = Arc::new(|| panic!("a missing restore request cannot reach the drives"));
    let clears = Arc::new(AtomicUsize::new(0));
    let observed = clears.clone();
    let hooks = RestoreHooks {
        lock: Arc::new(|_| panic!("a staging failure must not take the object lock")),
        placed: Arc::new(|_| panic!("a staging failure must not start publication")),
        clear: Arc::new(move || { observed.fetch_add(1, Ordering::SeqCst); }),
    };
    let obj = ObjRef { bucket: "bucket", object: "dir/object" };
    let options = ObjectOptions { version_id: VERSION.to_string(), ..Default::default() };
    let error = set.restore_version(&Ctx::background(), obj, options, hooks).await.unwrap_err();
    assert_eq!(error.to_string(), RequestError::InvalidArgument.to_string());
    assert_eq!(clears.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn publication_releases_the_lock_before_clearing_an_attempt_that_could_not_commit() {
    let mut set = offline_restore_set();
    set.get_disks = Arc::new(|| panic!("placement rejection must prevent a generation read"));
    let steps = Arc::new(std::sync::Mutex::new(Vec::new()));
    let locked = steps.clone();
    let placed = steps.clone();
    let cleared = steps.clone();
    let hooks = RestoreHooks {
        lock: Arc::new(move |ctx| {
            locked.lock().unwrap().push("lock");
            let unlocked = locked.clone();
            let release: Box<dyn FnOnce() + Send> = Box::new(move || unlocked.lock().unwrap().push("unlock"));
            Box::pin(async move { Ok((LockContext { ctx, cancel: None }, release)) })
        }),
        placed: Arc::new(move |_| {
            placed.lock().unwrap().push("placed");
            Box::pin(async { Err(anyhow::anyhow!("placement unavailable")) })
        }),
        clear: Arc::new(move || cleared.lock().unwrap().push("clear")),
    };
    let state = RestoreStage { version_id: VERSION.to_string(), ..Default::default() };
    let options = ObjectOptions::default();
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "o" }, state: &state, options: &options, placed: &hooks.placed };

    let error = set.publish_staged(&s3lite_ctx::Ctx::background(), &commit, &hooks).await.unwrap_err();
    assert_eq!(error.to_string(), "placement unavailable");
    assert_eq!(*steps.lock().unwrap(), ["lock", "placed", "unlock", "clear"]);
}

#[tokio::test]
async fn publication_lock_refusal_preserves_a_superseding_attempt() {
    let mut set = offline_restore_set();
    set.get_disks = Arc::new(|| panic!("a refused lock must prevent a generation read"));
    let clears = Arc::new(AtomicUsize::new(0));
    let observed = clears.clone();
    let mut hooks = RestoreHooks {
        lock: Arc::new(|_| Box::pin(async { Err(RestoreLockRefused.into()) })),
        placed: Arc::new(|_| panic!("a refused lock must prevent the placement check")),
        clear: Arc::new(move || { observed.fetch_add(1, Ordering::SeqCst); }),
    };
    let state = RestoreStage { version_id: VERSION.to_string(), ..Default::default() };
    let options = ObjectOptions::default();
    let placed = hooks.placed.clone();
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "o" }, state: &state, options: &options, placed: &placed };

    let failure = set.publish_staged(&Ctx::background(), &commit, &hooks).await.unwrap_err();
    assert!(failure.downcast_ref::<RestoreLockRefused>().is_some());
    assert_eq!(clears.load(Ordering::SeqCst), 1);

    hooks.lock = Arc::new(|_| Box::pin(async { Err(RestoreError::RestoreSuperseded.into()) }));
    let failure = set.publish_staged(&Ctx::background(), &commit, &hooks).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &RestoreError::RestoreSuperseded));
    assert_eq!(clears.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_failed_generation_read_after_placement_cannot_create_a_publication() {
    let mut set = offline_restore_set();
    let steps = Arc::new(Mutex::new(Vec::new()));
    let looked_up = steps.clone();
    set.get_disks = Arc::new(move || {
        looked_up.lock().unwrap().push("read");
        vec![None; 4]
    });
    let placed_steps = steps.clone();
    let placed: RestorePlacedFn = Arc::new(move |_| {
        placed_steps.lock().unwrap().push("placed");
        Box::pin(async { Ok(()) })
    });
    let state = RestoreStage { fi: staged_version(), version_id: VERSION.to_string(), ..Default::default() };
    let options = ObjectOptions::default();
    let commit = RestoreCommit {
        obj: ObjRef { bucket: "bucket", object: "dir/object" },
        state: &state,
        options: &options,
        placed: &placed,
    };

    let (publication, error) = set.commit_restore(&Ctx::background(), &commit).await;
    assert!(publication.is_none());
    let error = error.expect("all drives are offline");
    let quorum = s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).expect("read quorum failure");
    assert_eq!(quorum.bucket, "bucket");
    assert_eq!(quorum.object, "dir/object");
    assert_eq!(*steps.lock().unwrap(), ["placed", "read"]);
}

fn offline_publication() -> RestorePublication {
    RestorePublication {
        bucket: "b".to_string(),
        object: "o".to_string(),
        version_id: VERSION.to_string(),
        quorum: 3,
        dist: vec![4, 2, 1, 3],
        ..Default::default()
    }
}

#[tokio::test]
async fn convergence_with_all_drives_offline_leaves_the_publication_incomplete() {
    let set = offline_restore_set();
    let publication = offline_publication();
    let (held, published, converged) = publication.classify(&Ctx::background(), &set.get_disks()).await.unwrap();
    assert_eq!(held, [false; 4]);
    assert_eq!((published, converged), (0, 0));
    let (outcome, error) = set.converge_restore(&s3lite_ctx::Ctx::background(), &publication).await;
    assert_eq!(outcome, RestoreConvergence::RestoreIncomplete);
    let error = error.expect("too few drives for write quorum");
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum), "{error:#}");
}

#[tokio::test(start_paused = true)]
async fn cleanup_retries_take_a_fresh_lock_and_stop_after_shutdown() {
    let set = offline_restore_set();
    let pause = Duration::from_secs(1);
    *set.deps.ilm.restore_publication_delays.write() = vec![pause; 3];
    let shutdown = set.deps.ilm.restore_shutdown.clone();
    let contexts = Arc::new(Mutex::new(Vec::<Ctx>::new()));
    let releases = Arc::new(AtomicUsize::new(0));
    let received = contexts.clone();
    let released = releases.clone();
    let stop = shutdown.clone();

    let lock: RestoreLockFn = Arc::new(move |ctx| {
        let first_try = {
            let mut previous = received.lock().unwrap();
            assert!(previous.iter().all(Ctx::is_cancelled));
            assert!(!ctx.is_cancelled());
            previous.push(ctx.clone());
            previous.len() == 1
        };
        if first_try {
            return Box::pin(async { Err(RestoreLockRefused.into()) });
        }
        let unlock_context = ctx.clone();
        let released = released.clone();
        let stop = stop.clone();
        let unlock: Box<dyn FnOnce() + Send> = Box::new(move || {
            assert!(!unlock_context.is_cancelled());
            released.fetch_add(1, Ordering::SeqCst);
            stop.cancel();
        });
        Box::pin(async move { Ok((LockContext { ctx, cancel: None }, unlock)) })
    });

    set.converge_with_retries(&offline_publication(), &lock).await;
    assert!(shutdown.is_cancelled());
    assert_eq!(releases.load(Ordering::SeqCst), 1);
    let contexts = contexts.lock().unwrap();
    assert_eq!(contexts.len(), 2);
    assert!(contexts.iter().all(Ctx::is_cancelled));
}

#[derive(Clone)]
struct RestoreLockSpy {
    fails: bool,
    acquired: Arc<AtomicUsize>,
    released: Arc<AtomicUsize>,
}

impl RestoreLockSpy {
    fn hook(&self) -> RestoreLockFn {
        let locker = Arc::new(self.clone());
        let timeout = s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout(
            Duration::from_secs(2),
            Duration::from_secs(1),
        );
        restore_lock_fn(move || locker.clone(), timeout)
    }
}

#[derive(Debug)]
struct RestoreLockRefused;

impl std::fmt::Display for RestoreLockRefused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("restore lock refused")
    }
}

impl std::error::Error for RestoreLockRefused {}

impl s3lite_ports::ports::locking::RWLocker for RestoreLockSpy {
    fn get_lock<'a, 'b, 'c, 'async_trait>(
        &'a self,
        ctx: &'b s3lite_ctx::Ctx,
        _timeout: &'c s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<s3lite_types::reloc::locking::LockContext>> + Send + 'async_trait>,
    >
    where
        'a: 'async_trait,
        'b: 'async_trait,
        'c: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.acquired.fetch_add(1, Ordering::SeqCst);
            if self.fails {
                return Err(anyhow::Error::new(RestoreLockRefused));
            }
            Ok(s3lite_types::reloc::locking::LockContext { ctx: ctx.clone(), cancel: None })
        })
    }

    fn unlock_exclusive(&self, _lock: s3lite_types::reloc::locking::LockContext) {
        self.released.fetch_add(1, Ordering::SeqCst);
    }

    fn get_r_lock<'a, 'b, 'c, 'async_trait>(
        &'a self,
        ctx: &'b s3lite_ctx::Ctx,
        _timeout: &'c s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<s3lite_types::reloc::locking::LockContext>> + Send + 'async_trait>,
    >
    where
        'a: 'async_trait,
        'b: 'async_trait,
        'c: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(s3lite_types::reloc::locking::LockContext { ctx: ctx.clone(), cancel: None }) })
    }

    fn r_unlock(&self, _lock: s3lite_types::reloc::locking::LockContext) {}
}

#[tokio::test]
async fn strict_unit_restore_lock_hook_releases_the_acquired_context_once() {
    let acquired = Arc::new(AtomicUsize::new(0));
    let released = Arc::new(AtomicUsize::new(0));
    let hook = RestoreLockSpy { fails: false, acquired: acquired.clone(), released: released.clone() }.hook();

    let (lock, release) = hook(s3lite_ctx::Ctx::background()).await.unwrap();
    assert!(lock.cancel.is_none());
    assert_eq!(acquired.load(Ordering::SeqCst), 1);
    release();
    assert_eq!(released.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn strict_unit_restore_lock_hook_propagates_typed_refusal_without_release() {
    let acquired = Arc::new(AtomicUsize::new(0));
    let released = Arc::new(AtomicUsize::new(0));
    let hook = RestoreLockSpy { fails: true, acquired: acquired.clone(), released: released.clone() }.hook();

    let result = hook(s3lite_ctx::Ctx::background()).await;
    let Err(error) = result else { panic!("the lock refusal must be returned") };
    assert!(error.downcast_ref::<RestoreLockRefused>().is_some());
    assert_eq!(acquired.load(Ordering::SeqCst), 1);
    assert_eq!(released.load(Ordering::SeqCst), 0);
}

#[test]
fn publication_keeps_prior_revision_evidence_when_the_convergence_entry_cannot_be_serialized() {
    let set = offline_restore_set();
    let entry = FileInfo {
        data_dir: "unrecognized-data-directory".to_string(),
        ..staged_version()
    };
    let before = revision_of("original drive revision");
    let state = RestoreStage {
        version_id: VERSION.to_string(),
        staged: vec![false; 4],
        ..Default::default()
    };
    let generation = RestoreGeneration {
        fi: entry,
        disks: vec![None; 4],
        revs: vec![None, Some(before.clone()), None, None],
        ..Default::default()
    };
    let options = ObjectOptions::default();
    let placed: RestorePlacedFn = Arc::new(|_| Box::pin(async { Ok(()) }));
    let commit = RestoreCommit {
        obj: ObjRef {
            bucket: "archive",
            object: "reports/summary",
        },
        state: &state,
        options: &options,
        placed: &placed,
    };
    let plan = set.plan_publication(&commit, &generation);

    assert!(plan.publication.before[1].as_ref() == Some(&before));
    assert!(plan.publication.any_before.contains(&before));
    assert!(matches!(
        plan.publication.known_entry(&before, 1),
        Ok(KnownEntry::Before)
    ));
    assert!(plan.publication.conv_keys.is_empty());
    assert!(
        plan.publication
            .conv
            .iter()
            .all(|entry| entry.data_dir == "unrecognized-data-directory")
    );
    assert!(plan.publication.published.is_empty());
    assert!(plan.targets.iter().all(Option::is_none));
}
