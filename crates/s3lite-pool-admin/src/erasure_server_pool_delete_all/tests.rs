use crate::erasure_server_pool_delete_all::copies_delete::{check_revision, delete_all_refuses, delete_version_on_drives, history_of};
use crate::erasure_server_pool_delete_all::delete_all_writes::DeleteAllWrites;
use crate::erasure_server_pool_delete_all::delete_all_budget_t::DeleteAllBudgetT;
use crate::erasure_server_pool_delete_all::delete_all_purge::budget_spent;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

fn approved(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(ToString::to_string).collect()
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(seconds, 0)
}

#[test]
fn a_write_that_cannot_be_ordered_makes_the_history_of_the_pool_unreadable() {
    let undated = FileInfo::default();
    let error = history_of(&[vec![undated]], ObjectRef::new("bucket", "object")).err().expect("a write without a time is refused");
    assert!(is_err_read_quorum(&error));
}

#[test]
fn the_copies_of_two_pools_are_one_version_and_the_newer_version_comes_first() {
    let now = at(1_700_000_000);
    let copy = |id: &str, age: u64| FileInfo { version_id: id.to_string(), mod_time: now - std::time::Duration::from_secs(age), ..Default::default() };
    let history = history_of(&[vec![copy("old", 20), copy("new", 5)], vec![copy("old", 20)]], ObjectRef::new("bucket", "object")).expect("the history");
    let shape: Vec<(String, usize)> = history.iter().map(|version| (version.id.clone(), version.copies.len())).collect();
    assert_eq!(shape, vec![("new".to_string(), 1), ("old".to_string(), 2)]);
}

#[test]
fn a_revision_that_is_transitioned_refuses_the_purge_and_a_free_version_or_one_nobody_approved_is_passed_over() {
    let ctx = Ctx::background();
    let ids = approved(&["v1"]);
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new("bucket", "object"), ids: &ids, lock_enabled: false };
    let mut writes = None;

    let tiered = FileInfo { version_id: "v1".to_string(), transition_status: "complete".to_string(), ..Default::default() };
    assert!(check_revision(check, &tiered, &mut writes).is_err(), "the remote object of a transitioned revision is not the purge's to drop");

    let mut free = FileInfo { version_id: "v1".to_string(), transition_status: "complete".to_string(), ..Default::default() };
    free.set_tier_free_version();
    assert!(check_revision(check, &free, &mut writes).is_ok(), "a free version is the cleanup's own");

    let mut locked = FileInfo { version_id: "v1".to_string(), ..Default::default() };
    locked.metadata.insert("x-amz-object-lock-mode".to_string(), "COMPLIANCE".to_string());
    locked.metadata.insert("x-amz-object-lock-retain-until-date".to_string(), (s3lite_time::Timestamp::now() + std::time::Duration::from_secs(3600)).to_rfc3339_nano());
    assert!(check_revision(check, &locked, &mut writes).is_ok(), "the lock is not looked at in a bucket without object lock");
    let guarded = DeleteAllCheck { lock_enabled: true, ..check };
    assert!(check_revision(guarded, &locked, &mut writes).is_err(), "a revision under retention keeps the key");

    let unapproved = FileInfo { version_id: "v2".to_string(), ..Default::default() };
    assert!(check_revision(check, &unapproved, &mut writes).is_ok(), "a revision the purge did not approve is left alone");
}

#[test]
fn a_purge_has_spent_its_budget_by_the_number_of_versions_it_removed_or_by_the_time_it_ran() {
    let budget = DeleteAllBudgetT { versions: 3, duration: Duration::from_secs(60) };
    assert!(!budget_spent(2, Duration::from_secs(59), &budget));
    assert!(budget_spent(3, Duration::from_secs(1), &budget), "the versions are used up");
    assert!(budget_spent(1, Duration::from_secs(60), &budget), "the time is used up");
}

#[test]
fn a_revision_is_refused_by_its_tier_or_by_its_lock_and_is_recorded_when_the_batch_authorizes_the_writes() {
    let ctx = Ctx::background();
    let tiered = FileInfo { version_id: "v1".to_string(), transition_status: "complete".to_string(), ..Default::default() };
    assert!(delete_all_refuses(&ctx, "bucket", "object", &tiered, false).is_err(), "transitioned");
    let plain = FileInfo { version_id: "v1".to_string(), ..Default::default() };
    assert!(delete_all_refuses(&ctx, "bucket", "object", &plain, true).is_ok(), "no retention on the revision");

    let ids = approved(&["v1"]);
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new("bucket", "object"), ids: &ids, lock_enabled: false };
    let mut writes = Some(DeleteAllWrites { bucket: "bucket".to_string(), name: "object".to_string(), seen: HashSet::new(), versions: Vec::new() });
    check_revision(check, &plain, &mut writes).expect("an approved revision");
    assert_eq!(writes.expect("the writes").versions.len(), 1, "the revision is recorded for the authorization");
}

#[test]
fn history_groups_null_writes_and_preserves_the_order_and_identity_of_the_selected_copies() {
    let older_null = FileInfo { mod_time: at(100), size: 10, ..Default::default() };
    let latest_null = FileInfo {
        version_id: NULL_VERSION_ID.to_string(), mod_time: at(300), size: 20,
        metadata: HashMap::from([("etag".to_string(), "selected-etag".to_string())]),
        ..Default::default()
    };
    let marker = FileInfo { version_id: "marker".to_string(), mod_time: at(200), deleted: true, ..Default::default() };
    let object = ObjectRef::new("photos", "image.jpg");
    assert!(history_of(&[], object).unwrap().is_empty());
    let history = history_of(&[vec![older_null, marker], vec![latest_null]], object).unwrap();
    assert_eq!(history.iter().map(|version| version.id.as_str()).collect::<Vec<_>>(), [NULL_VERSION_ID, "marker"]);
    let copies = &history[0].copies;
    assert_eq!(copies.iter().map(|copy| (copy.pool, copy.fi.mod_time)).collect::<Vec<_>>(), [(1, at(300)), (0, at(100))]);

    let null = ObjectInfo { mod_time: at(300), size: 20, e_tag: "selected-etag".to_string(), ..Default::default() };
    let marker = ObjectInfo { version_id: "marker".to_string(), mod_time: at(200), delete_marker: true, ..Default::default() };
    assert!(delete_all_approved(&history, &[null.clone(), marker.clone()]));
    assert!(!delete_all_approved(&history, std::slice::from_ref(&null)));
    assert!(!delete_all_approved(&history, &[marker.clone(), null.clone()]));
    for changed in [
        ObjectInfo { version_id: "changed-version".to_string(), ..null.clone() },
        ObjectInfo { mod_time: at(301), ..null.clone() },
        ObjectInfo { delete_marker: true, ..null.clone() },
        ObjectInfo { e_tag: "changed-etag".to_string(), ..null.clone() },
        ObjectInfo { size: 21, ..null.clone() },
    ] {
        assert!(!delete_all_approved(&history, &[changed, marker.clone()]));
    }
}

#[test]
fn legal_hold_refuses_an_approved_null_revision_with_the_decoded_object_name() {
    let ctx = Ctx::background();
    let object = encode_dir_object("folder/");
    let mut held = FileInfo::default();
    held.metadata.insert("x-amz-object-lock-legal-hold".to_string(), "ON".to_string());
    assert!(delete_all_refuses(&ctx, "photos", &object, &held, false).is_ok());

    let error = delete_all_refuses(&ctx, "photos", &object, &held, true).unwrap_err();
    let locked = s3lite_errkit::find::<_, ObjectLocked>(&error).expect("object lock failure");
    assert_eq!((locked.bucket.as_str(), locked.object.as_str(), locked.version_id.as_str()), ("photos", "folder/", NULL_VERSION_ID));

    held.deleted = true;
    assert!(delete_all_refuses(&ctx, "photos", &object, &held, true).is_ok());
}

#[test]
fn purge_authorization_keeps_each_distinct_version_and_tag_snapshot_once() {
    let mut writes = DeleteAllWrites { bucket: "photos".to_string(), name: "image.jpg".to_string(), seen: HashSet::new(), versions: Vec::new() };
    let tagged = |version: &str, tags: &str| FileInfo {
        version_id: version.to_string(),
        metadata: HashMap::from([(crate::internal::http::AMZ_OBJECT_TAGGING.to_string(), tags.to_string())]),
        ..Default::default()
    };
    for revision in [tagged("", "team=one"), tagged(NULL_VERSION_ID, "team=one"), tagged("", "team=two"), tagged("older", "team=one"), tagged("older", "team=one")] {
        writes.add(&revision);
    }

    let versions: Vec<_> = writes.versions.iter().map(|version| (version.version_id.as_str(), version.user_tags.as_str())).collect();
    assert_eq!(versions, [(NULL_VERSION_ID, "team=one"), (NULL_VERSION_ID, "team=two"), ("older", "team=one")]);
    assert!(writes.versions.iter().all(|version| version.bucket == "photos" && version.name == "image.jpg"));
}

fn set_with_missing_drives() -> ErasureObjects {
    ErasureObjects {
        set_drive_count: 4, default_parity_count: 2, set_index: 0, pool_index: 0,
        get_disks: Arc::new(|| vec![None; 4]),
        get_lockers: Arc::new(|| panic!("history checks do not acquire locks")),
        get_endpoints: Arc::new(Vec::new), get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false), deps: ObjectLayerDeps::standalone(),
    }
}

#[test]
fn a_drive_history_accepts_absence_and_records_only_approved_decoded_versions() {
    const MARKER: &str = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f23";
    const UNAPPROVED: &str = "2d8ca51a-76cf-4f1f-9ec4-28e1582cf2c9";
    let set = set_with_missing_drives();
    let ctx = Ctx::background();
    let ids = approved(&[MARKER]);
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new("photos", "image.jpg"), ids: &ids, lock_enabled: true };
    let mut writes = Some(DeleteAllWrites { bucket: "photos".to_string(), name: "image.jpg".to_string(), seen: HashSet::new(), versions: Vec::new() });
    for missing in [StorageError::FileNotFound, StorageError::VolumeNotFound] {
        set.check_drive_history(check, Err(&missing.into()), &mut writes).unwrap();
    }
    assert!(writes.as_ref().unwrap().versions.is_empty());

    let mut xl = XlMetaV2::default();
    for (id, modified) in [(MARKER, at(1_700_000_000)), (UNAPPROVED, at(1_699_999_999))] {
        xl.add_version(FileInfo { version_id: id.to_string(), mod_time: modified, deleted: true, ..Default::default() }).unwrap();
    }
    let raw = RawFileInfo { buf: Some(xl.append_to(Vec::new()).unwrap()) };
    set.check_drive_history(check, Ok(&raw), &mut writes).unwrap();
    let writes = writes.unwrap();
    assert_eq!(writes.versions.len(), 1);
    assert_eq!(writes.versions[0].version_id, MARKER);
    assert!(writes.versions[0].delete_marker);
}

#[test]
fn an_unreadable_or_unrecognized_drive_history_refuses_the_purge() {
    let set = set_with_missing_drives();
    let ctx = Ctx::background();
    let ids = HashSet::new();
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new("photos", "image.jpg"), ids: &ids, lock_enabled: false };
    let read_error = StorageError::DiskNotFound.into();
    let raw = RawFileInfo { buf: Some(b"unrecognized metadata".to_vec()) };
    for read in [Err(&read_error), Ok(&raw)] {
        let error = set.check_drive_history(check, read, &mut None).unwrap_err();
        assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some());
    }
}

#[tokio::test]
async fn missing_drives_refuse_history_but_cancellation_takes_precedence() {
    let set = set_with_missing_drives();
    let ctx = Ctx::background();
    let ids = approved(&[NULL_VERSION_ID]);
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new("photos", "image.jpg"), ids: &ids, lock_enabled: false };
    assert!(context_error(&ctx).is_none());
    let error = set.delete_all_drives(check, &mut None).await.err().expect("missing drive must refuse history");
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some());

    ctx.cancel();
    let error = set.delete_all_drives(check, &mut None).await.err().expect("cancellation must be reported");
    assert!(s3lite_ctx::is_canceled(&error));
}

#[tokio::test]
async fn selected_missing_drives_report_an_error_for_each_requested_index() {
    let ctx = Ctx::background();
    let disks = [None, None, None];
    let object = ObjectRef::new("photos", "image.jpg");
    let version = FileInfo { version_id: NULL_VERSION_ID.to_string(), ..Default::default() };
    assert!(delete_version_on_drives(&ctx, object, &version, &disks, &[]).await.is_empty());

    let result = delete_version_on_drives(&ctx, object, &version, &disks, &[2, 0]).await;
    assert_eq!(result.len(), 2);
    assert!(result.iter().all(|item| s3lite_errkit::has(item.as_ref().unwrap(), &StorageError::DiskNotFound)));
}
