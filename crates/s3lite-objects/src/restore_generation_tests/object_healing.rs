use super::*;
use crate::admin_types::{DRIVE_STATE_CORRUPT, DRIVE_STATE_MISSING, DRIVE_STATE_OFFLINE, DRIVE_STATE_OK, HealOpts};
use crate::prelude::Result;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_ports::ports::storage::{StoragePath, VersionLoc};
use s3lite_types::cmd::endpoint::new_endpoint;

pub(super) fn set_with_endpoints() -> (ErasureObjects, Vec<Arc<drive::MetadataDrive>>) {
    let endpoints: Vec<_> = (0..4)
        .map(|index| new_endpoint(&format!("/disks/{index}")).unwrap())
        .collect();
    let drives: Vec<_> = endpoints
        .iter()
        .map(|endpoint| {
            Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_endpoint(endpoint.clone()))
        })
        .collect();
    let mut set = erasure_set(
        drives
            .iter()
            .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    set.get_endpoints = Arc::new(move || endpoints.clone());
    (set, drives)
}

async fn upload(set: &ErasureObjects) -> ObjectInfo {
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    set.put_object("reports", "report.csv", &mut object_upload::hello_body(), options)
        .await
        .unwrap()
}

async fn shard(drive: &drive::MetadataDrive, version_id: &str) -> Result<FileInfo> {
    let path = StoragePath::new("reports", "report.csv");
    let version = VersionLoc {
        origvolume: String::new(),
        path,
        version_id: version_id.into(),
    };
    let options = ReadOptions {
        read_data: true,
        ..Default::default()
    };
    drive.read_version(&Ctx::background(), version, options).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn healing_rebuilds_the_exact_inline_shard_on_a_drive_that_lost_its_object() {
    let (set, drives) = set_with_endpoints();
    let uploaded = upload(&set).await;
    let lost = &drives[1];
    let original = shard(lost, &uploaded.version_id).await.unwrap();
    lost.lose_object("reports", "report.csv");
    let object = ObjectRef::new("reports", "report.csv");

    let (result, error) = set
        .heal_object(&Ctx::background(), object, &uploaded.version_id, HealOpts::default())
        .await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(result.before.drives[1].state, DRIVE_STATE_MISSING);
    assert!(result.after.drives.iter().all(|drive| drive.state == DRIVE_STATE_OK));
    let repaired = shard(lost, &uploaded.version_id).await.unwrap();
    assert_eq!(repaired.data, original.data);
    assert_eq!(repaired.erasure.index, original.erasure.index);
    assert_eq!(repaired.mod_time, original.mod_time);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_heal_dry_run_reports_the_missing_shard_without_repairing_it() {
    let (set, drives) = set_with_endpoints();
    let uploaded = upload(&set).await;
    drives[1].lose_object("reports", "report.csv");
    let object = ObjectRef::new("reports", "report.csv");
    let options = HealOpts {
        dry_run: true,
        ..Default::default()
    };

    let (result, error) = set
        .heal_object(&Ctx::background(), object, &uploaded.version_id, options)
        .await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(result.before.drives[1].state, DRIVE_STATE_MISSING);
    assert_eq!(result.after.drives[1].state, DRIVE_STATE_MISSING);
    assert!(s3lite_errkit::has(
        &shard(&drives[1], &uploaded.version_id).await.unwrap_err(),
        &StorageError::FileVersionNotFound
    ));
    assert!(shard(&drives[0], &uploaded.version_id).await.is_ok());
}

#[tokio::test]
async fn healing_an_absent_version_reports_missing_drives() {
    let (set, _) = set_with_endpoints();
    let version = object_info().version_id;
    let object = ObjectRef::new("reports", "report.csv");
    let (result, error) = set
        .heal_object(&Ctx::background(), object, &version, HealOpts::default())
        .await;
    assert!(is_err_version_not_found(&error.unwrap()));
    assert_eq!(result.version_id, version);
    assert_eq!(result.before.drives.len(), 4);
    assert!(
        result
            .before
            .drives
            .iter()
            .all(|drive| drive.state == DRIVE_STATE_MISSING)
    );
}

#[tokio::test]
async fn directory_healing_repairs_an_absent_copy_only_outside_dry_run() {
    let (set, drives) = set_with_endpoints();
    for drive in &drives[..3] {
        drive.set_directories(&["reports/archive"]);
    }
    drives[3].set_directories(&[]);
    let ctx = Ctx::background();
    let object = ObjectRef::new("reports", "archive/");
    let dry_run = HealOpts { dry_run: true, ..Default::default() };

    let (probe, error) = set.heal_object_dir(&ctx, object, &dry_run).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(probe.before.drives[3].state, DRIVE_STATE_MISSING);
    assert_eq!(probe.after.drives[3].state, DRIVE_STATE_MISSING);
    assert!(!drives[3].contains_directory("reports/archive"));

    let (healed, error) = set.heal_object_dir(&ctx, object, &HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(healed.before.drives[3].state, DRIVE_STATE_MISSING);
    assert!(healed.after.drives.iter().all(|drive| drive.state == DRIVE_STATE_OK));
    assert!(drives[3].contains_directory("reports/archive"));
}

#[tokio::test]
async fn directory_healing_removes_a_minority_copy_when_removal_is_requested() {
    let (set, drives) = set_with_endpoints();
    drives[0].set_directories(&["reports/obsolete"]);
    for drive in &drives[1..] {
        drive.set_directories(&[]);
    }
    let ctx = Ctx::background();
    let object = ObjectRef::new("reports", "obsolete/");
    let dry_run = HealOpts { remove: true, dry_run: true, ..Default::default() };
    let (_, error) = set.heal_object_dir(&ctx, object, &dry_run).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::FileNotFound));
    assert!(drives[0].contains_directory("reports/obsolete"));

    let remove = HealOpts { remove: true, ..Default::default() };
    let (_, error) = set.heal_object_dir(&ctx, object, &remove).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::FileNotFound));
    assert!(drives.iter().all(|drive| !drive.contains_directory("reports/obsolete")));
}

#[tokio::test]
async fn a_removal_run_checks_abandoned_parts_on_each_drive_even_after_a_fault() {
    let (set, drives) = set_with_endpoints();
    let ctx = Ctx::background();
    let dry_run = HealOpts { remove: true, dry_run: true, ..Default::default() };
    set.check_abandoned_parts(&ctx, "reports", "report.csv", &dry_run).await.unwrap();
    assert!(drives.iter().all(|drive| drive.cleanup_calls().is_empty()));

    drives[0].fail_next_write();
    let remove = HealOpts { remove: true, ..Default::default() };
    set.check_abandoned_parts(&ctx, "reports", "report.csv", &remove).await.unwrap();
    let expected = [("reports".to_string(), "report.csv".to_string())];
    for drive in &drives {
        assert_eq!(drive.cleanup_calls(), expected);
    }
}

#[tokio::test]
async fn healing_trace_reports_the_version_damage_and_abandoned_cleanup_separately() {
    use crate::admin_types::{HEAL_DEEP_SCAN, TRACE_HEALING};
    use tokio_util::sync::CancellationToken;

    let (set, _) = set_with_endpoints();
    let stop = CancellationToken::new();
    let _stop_on_exit = stop.clone().drop_guard();
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    set.deps
        .tele
        .trace
        .subscribe(TRACE_HEALING, send, stop.clone(), None)
        .unwrap();
    let ctx = Ctx::background();
    let version_id = object_info().version_id;
    let options = HealOpts {
        dry_run: true,
        scan_mode: HEAL_DEEP_SCAN,
        ..Default::default()
    };
    let (_, error) = set
        .perform_heal_object(&ctx, ObjectRef::new("reports", "report.csv"), &version_id, options)
        .await;
    let error = error.unwrap();
    let heal = receive.try_recv().unwrap();
    assert_eq!(heal.trace_type, TRACE_HEALING);
    assert_eq!(heal.path, "reports/report.csv");
    assert_eq!(heal.custom["version-id"], version_id);
    assert_eq!(heal.custom["disks"], "4");
    assert_eq!(heal.custom["dry"], "true");
    assert_eq!(heal.error, error.to_string());
    assert_eq!(heal.heal_result.unwrap().get_missing_counts(), (4, 4));

    let options = HealOpts {
        remove: true,
        ..Default::default()
    };
    set.check_abandoned_parts(&ctx, "reports", "report.csv", &options)
        .await
        .unwrap();
    let cleanup = receive.try_recv().unwrap();
    assert_eq!(cleanup.path, heal.path);
    assert_ne!(cleanup.func_name, heal.func_name);
    assert!(cleanup.custom.is_empty());
    assert!(cleanup.error.is_empty());
    assert!(cleanup.heal_result.is_none());
}

#[tokio::test]
async fn healing_waits_for_restore_state_to_agree_before_rewriting_a_version() {
    let (set, drives) = set_with_endpoints();
    let mut info = object_info();
    info.transition_status = internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
    info.transition_tier = "archive".into();
    info.transitioned_obj_name = "archive-key".into();
    info.transition_version_id = "remote-version-1".into();
    let ctx = Ctx::background();
    let object = ObjectRef::new("reports", "report.csv");
    let key = StoragePath::new(object.bucket, object.object);
    for (index, drive) in drives.iter().enumerate() {
        let mut version = info.clone();
        version.erasure.index = version.erasure.distribution[index];
        if index < 2 {
            version.metadata.insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
            version.metadata.insert(RESTORE_ATTEMPT_KEY.into(), "restore-attempt-1".into());
        }
        drive.write_metadata(&ctx, String::new(), key.clone(), version).await.unwrap();
    }
    let (_, error) = set.heal_object(&ctx, object, &info.version_id, HealOpts::default()).await;
    let error = error.unwrap();
    assert!(is_err_read_quorum(&error), "{error:#}");
    let generation = set.read_restore_generation(&ctx, address(&info)).await.unwrap();
    assert!(generation.split);
    assert_eq!(generation.ongoing, HashMap::from([("restore-attempt-1".into(), true)]));
}

#[tokio::test]
async fn healing_reports_a_failed_shard_commit_and_leaves_the_available_copies_readable() {
    let (set, drives) = set_with_endpoints();
    let object = ObjectRef::new("reports", "report.csv");
    let uploaded = upload(&set).await;
    let target = &drives[2];
    target.lose_object(object.bucket, object.object);
    target.fail_next_write();
    let ctx = Ctx::background();
    let (reported, error) = set.heal_object(&ctx, object, &uploaded.version_id, HealOpts::default()).await;
    let error = error.unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert_eq!(reported.before.drives[2].state, DRIVE_STATE_MISSING);
    assert_eq!(reported.after.drives[2].state, DRIVE_STATE_MISSING);
    assert!(shard(target, &uploaded.version_id).await.is_err());
    let latest = set.get_object_info(object.bucket, object.object, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    assert_eq!(latest.version_id, uploaded.version_id);
    assert_eq!(latest.e_tag, uploaded.e_tag);
}

#[tokio::test]
async fn a_caller_holding_the_lock_can_heal_a_directory_through_the_object_entry_point() {
    use crate::internal::logger;

    let (set, drives) = set_with_endpoints();
    for drive in &drives[..3] {
        drive.set_directories(&["reports/archive"]);
    }
    drives[3].set_directories(&[]);
    let object = ObjectRef::new("reports", "archive/");
    let origin = logger::RequestOrigin { api: "Heal", ..Default::default() };
    let request = logger::new_req_info(&origin, object.bucket, object.object);
    let ctx = logger::set_req_info(&Ctx::background(), request);
    let lock = set.new_ns_lock(object.bucket, object.object);
    let held = lock.get_lock(&ctx, &set.deps.operation_timeout).await.unwrap();
    let _release = scopeguard::guard((lock, held), |(lock, held)| lock.unlock_exclusive(held));
    let options = HealOpts { no_lock: true, ..Default::default() };

    let (healed, error) = set.heal_object(&ctx, object, "", options).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(healed.before.drives[3].state, DRIVE_STATE_MISSING);
    assert_eq!(healed.after.drives[3].state, DRIVE_STATE_OK);
    assert!(drives[3].contains_directory("reports/archive"));
}

#[tokio::test]
async fn a_heal_that_removes_nothing_never_looks_for_abandoned_parts() {
    let (set, drives) = set_with_endpoints();
    let keep = HealOpts { remove: false, ..Default::default() };
    set.check_abandoned_parts(&Ctx::background(), "reports", "report.csv", &keep).await.unwrap();
    assert!(drives.iter().all(|drive| drive.cleanup_calls().is_empty()), "abandoned data is only removed when removal was asked for");
}

#[tokio::test]
async fn a_caller_that_holds_the_lock_cleans_abandoned_parts_without_locking() {
    let (set, drives) = set_with_endpoints();
    let remove = HealOpts { remove: true, no_lock: true, ..Default::default() };
    set.check_abandoned_parts(&Ctx::background(), "reports", "report.csv", &remove).await.unwrap();
    let expected = [("reports".to_string(), "report.csv".to_string())];
    for drive in &drives {
        assert_eq!(drive.cleanup_calls(), expected, "the cleanup still reached every drive of the set");
    }
}

#[tokio::test]
async fn a_minority_copy_of_a_directory_is_left_alone_when_nothing_may_be_removed() {
    let (set, drives) = set_with_endpoints();
    drives[0].set_directories(&["reports/archive"]);
    for drive in &drives[1..] {
        drive.set_directories(&[]);
    }
    let object = ObjectRef::new("reports", "archive/");
    let keep = HealOpts { remove: false, ..Default::default() };

    let (report, error) = set.heal_object_dir(&Ctx::background(), object, &keep).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::FileNotFound), "the directory is gone for the majority of the drives");
    assert_eq!(report.before.drives[0].state, DRIVE_STATE_OK);
    assert_eq!(report.before.drives[3].state, DRIVE_STATE_MISSING);
    assert!(drives[0].contains_directory("reports/archive"), "the only copy stays where it is");
}

#[tokio::test]
async fn a_directory_no_drive_holds_is_reported_absent_and_not_created() {
    let (set, drives) = set_with_endpoints();
    for drive in &drives {
        drive.set_directories(&[]);
    }
    let object = ObjectRef::new("reports", "archive/");

    let (report, error) = set.heal_object_dir(&Ctx::background(), object, &HealOpts::default()).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::FileNotFound));
    assert!(report.before.drives.iter().all(|drive| drive.state == DRIVE_STATE_MISSING));
    assert!(drives.iter().all(|drive| !drive.contains_directory("reports/archive")), "a directory no drive holds is not brought back by a heal");
}

#[tokio::test]
async fn a_directory_a_drive_reports_as_a_missing_bucket_is_created_there() {
    let (set, drives) = set_with_endpoints();
    for drive in &drives[..3] {
        drive.set_directories(&["reports/archive"]);
    }
    drives[3].set_directories(&[]);
    drives[3].list_fails_with(StorageError::VolumeNotFound);
    let object = ObjectRef::new("reports", "archive/");

    let (report, error) = set.heal_object_dir(&Ctx::background(), object, &HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(report.before.drives[3].state, DRIVE_STATE_MISSING);
    assert_eq!(report.after.drives[3].state, DRIVE_STATE_OK);
    assert!(drives[3].contains_directory("reports/archive"));
}

#[tokio::test]
async fn a_directory_that_appeared_between_the_look_and_the_make_is_reported_ok() {
    let (set, drives) = set_with_endpoints();
    for drive in &drives[..3] {
        drive.set_directories(&["reports/archive"]);
    }
    drives[3].set_directories(&["reports/archive"]);
    drives[3].list_fails_with(StorageError::FileNotFound);
    let object = ObjectRef::new("reports", "archive/");

    let (report, error) = set.heal_object_dir(&Ctx::background(), object, &HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(report.before.drives[3].state, DRIVE_STATE_MISSING);
    assert_eq!(report.after.drives[3].state, DRIVE_STATE_OK, "the drive answered that the directory is already there");
}

#[tokio::test]
async fn a_drive_that_went_down_while_the_directory_was_made_is_offline() {
    let (set, drives) = set_with_endpoints();
    for drive in &drives[..3] {
        drive.set_directories(&["reports/archive"]);
    }
    drives[3].set_directories(&[]);
    drives[3].list_fails_with(StorageError::FileNotFound);
    drives[3].fail_next_make_vol(StorageError::DiskNotFound);
    let object = ObjectRef::new("reports", "archive/");

    let (report, error) = set.heal_object_dir(&Ctx::background(), object, &HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(report.after.drives[3].state, DRIVE_STATE_OFFLINE);
    assert!(!drives[3].contains_directory("reports/archive"));
}

#[tokio::test]
async fn a_drive_that_refused_the_directory_for_another_reason_is_corrupt() {
    let (set, drives) = set_with_endpoints();
    for drive in &drives[..3] {
        drive.set_directories(&["reports/archive"]);
    }
    drives[3].set_directories(&[]);
    drives[3].list_fails_with(StorageError::FileNotFound);
    drives[3].fail_next_make_vol(StorageError::FileCorrupt);
    let object = ObjectRef::new("reports", "archive/");

    let (report, error) = set.heal_object_dir(&Ctx::background(), object, &HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(report.after.drives[3].state, DRIVE_STATE_CORRUPT, "a refusal that is neither a success nor a lost drive is damage");
}

#[tokio::test]
async fn a_drive_that_answers_the_directory_with_damage_is_corrupt_in_the_report() {
    let (set, drives) = set_with_endpoints();
    for drive in &drives[..3] {
        drive.set_directories(&["reports/archive"]);
    }
    drives[3].set_directories(&[]);
    drives[3].list_fails_with(StorageError::FileCorrupt);
    let object = ObjectRef::new("reports", "archive/");

    let (report, error) = set.heal_object_dir(&Ctx::background(), object, &HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(report.before.drives[3].state, DRIVE_STATE_CORRUPT);
    assert_eq!(report.after.drives[3].state, DRIVE_STATE_CORRUPT, "a damaged answer is not repaired by creating a directory");
    assert!(!drives[3].contains_directory("reports/archive"));
}

#[test]
fn a_drive_that_is_not_in_the_set_is_offline_in_the_default_report() {
    let (mut set, drives) = set_with_endpoints();
    let disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![
        Some(drives[0].clone() as Arc<dyn StorageAPI>),
        None,
        None,
        Some(drives[3].clone() as Arc<dyn StorageAPI>),
    ];
    set.get_disks = Arc::new(move || disks.clone());
    let subject = HealSubject::new(&set, ObjectRef::new("reports", "report.csv"), "report-v-1");

    let mut no_answers: Vec<Option<anyhow::Error>> = Vec::new();
    no_answers.resize_with(4, || None);
    let report = set.default_heal_result(&subject, &FileInfo::default(), &no_answers);
    assert_eq!(report.before.drives[1].state, DRIVE_STATE_OFFLINE, "a missing drive is offline, whatever the answer says");
    assert_eq!(report.after.drives[3].state, DRIVE_STATE_OK);
    assert_eq!(report.parity_blocks, 2);
    assert_eq!(report.data_blocks, 2);
}

#[tokio::test]
async fn healing_a_directory_no_drive_holds_is_reported_absent_through_the_object_entry_point() {
    let (set, drives) = set_with_endpoints();
    for drive in &drives {
        drive.set_directories(&[]);
    }
    let object = ObjectRef::new("reports", "archive/");

    let (report, error) = set.heal_object(&Ctx::background(), object, "", HealOpts::default()).await;
    let error = error.unwrap();
    assert!(is_err_object_not_found(&error), "{error:#}");
    assert_eq!(report.object, "archive/");
    assert!(report.before.drives.iter().all(|drive| drive.state == DRIVE_STATE_MISSING));
}

#[tokio::test]
async fn the_heal_audit_names_the_damage_it_could_not_repair() {
    use crate::internal::logger;

    let _registry = crate::erasure_object::info_version_dangling_audit_tests::AUDIT_REGISTRY.lock().unwrap();
    let (set, _) = set_with_endpoints();
    let audit = Arc::new(object_audit::AuditSink::recording("audit-v-1".into()));
    let target: Arc<dyn logger::Target> = audit.clone();
    assert!(logger::AUDIT_TARGETS.add_if_absent(target.clone()));
    let _remove_sink = scopeguard::guard(target, |own| {
        logger::AUDIT_TARGETS
            .mu
            .write()
            .retain(|target| !Arc::ptr_eq(target, &own));
    });

    let object = ObjectRef::new("reports", "audit-report.csv");
    let origin = logger::RequestOrigin { api: "Heal", ..Default::default() };
    let ctx = logger::set_req_info(&Ctx::background(), logger::new_req_info(&origin, object.bucket, object.object));

    let damaged = |count: usize, state: &str| -> Vec<admin_types::HealDriveInfo> {
        (0..count).map(|_| admin_types::HealDriveInfo { state: state.into(), ..Default::default() }).collect()
    };
    let mut result = admin_types::HealResultItem {
        bucket: object.bucket.into(),
        object: object.object.into(),
        version_id: "audit-v-1".into(),
        ..Default::default()
    };

    set.audit_heal_object(&ctx, &result, None);
    result.before.drives = damaged(2, DRIVE_STATE_CORRUPT);
    result.after.drives = damaged(1, DRIVE_STATE_CORRUPT);
    set.audit_heal_object(&ctx, &result, None);
    result.after.drives = damaged(2, DRIVE_STATE_CORRUPT);
    set.audit_heal_object(&ctx, &result, None);
    result.before.drives = Vec::new();
    result.after.drives = Vec::new();
    result.before.drives = damaged(3, DRIVE_STATE_MISSING);
    result.after.drives = damaged(2, DRIVE_STATE_MISSING);
    set.audit_heal_object(&ctx, &result, None);
    result.after.drives = damaged(3, DRIVE_STATE_MISSING);
    set.audit_heal_object(&ctx, &result, None);
    let failure = anyhow::anyhow!("the drive holding the only copy is offline");
    let clean = admin_types::HealResultItem { bucket: object.bucket.into(), object: object.object.into(), version_id: "audit-v-1".into(), ..Default::default() };
    set.audit_heal_object(&ctx, &clean, Some(&failure));

    let events = audit.recorded();
    let errors: Vec<&str> = events.iter().map(|event| event.error.as_str()).collect();
    assert_eq!(
        errors,
        [
            "",
            "",
            "unable to heal 2 corrupted blocks on drives",
            "",
            "unable to heal 3 missing blocks on drives",
            "the drive holding the only copy is offline",
        ]
    );
    assert!(events.iter().all(|event| event.event == "HealObject"));
    assert!(events.iter().all(|event| event.tags["healObject"] == "name=audit-report.csv,pool=1,set=1"));
}

/// A set over these drives that reports one endpoint per drive, as a real set does.
fn set_over(drives: &[Arc<drive::MetadataDrive>]) -> ErasureObjects {
    let endpoints: Vec<_> = (0..drives.len())
        .map(|index| new_endpoint(&format!("/disks/{index}")).unwrap())
        .collect();
    let mut set = erasure_set(
        drives
            .iter()
            .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    set.get_endpoints = Arc::new(move || endpoints.clone());
    set
}

/// A set whose every drive answers a metadata read with a corrupt xl.meta.
fn unreadable_set() -> ErasureObjects {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileCorrupt))))
        .collect();
    set_over(&drives)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_heal_that_cannot_take_the_namespace_lock_reports_the_lock_failure() {
    let (set, _) = set_with_endpoints();
    let uploaded = upload(&set).await;
    let object = ObjectRef::new("reports", "report.csv");

    let lock = set.new_ns_lock(object.bucket, object.object);
    let held = lock.get_lock(&Ctx::background(), &set.deps.operation_timeout).await.unwrap();

    // The heal waits a blink for the namespace lock instead of the default ten minutes.
    let mut deps = (*set.deps).clone();
    deps.operation_timeout = new_dynamic_timeout(std::time::Duration::from_millis(20), std::time::Duration::from_millis(10));
    let set = ErasureObjects { deps: Arc::new(deps), ..set };

    let (result, error) = set
        .heal_object(&Ctx::background(), object, &uploaded.version_id, HealOpts::default())
        .await;
    let error = error.expect("another writer holds the namespace lock");
    assert!(error.downcast_ref::<OperationTimedOut>().is_some(), "{error}");
    assert_eq!(result.bucket, "reports");
    assert!(result.before.drives.is_empty(), "the heal never reached a drive: {result:?}");
    lock.unlock_exclusive(held);
}

#[tokio::test]
async fn a_dry_run_reports_a_lost_metadata_quorum_without_deleting_anything() {
    let set = unreadable_set();
    let options = HealOpts {
        dry_run: true,
        ..Default::default()
    };

    let (result, error) = set
        .heal_object(&Ctx::background(), ObjectRef::new("reports", "report.csv"), &object_info().version_id, options)
        .await;
    let error = error.expect("no two drives agree on the metadata");
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "every drive answered with a corrupt xl.meta: {error}");
    assert_eq!(result.bucket, "reports");
}

#[tokio::test]
async fn a_lost_metadata_quorum_keeps_a_copy_that_is_not_dangling() {
    let set = unreadable_set();

    let (result, error) = set
        .heal_object(&Ctx::background(), ObjectRef::new("reports", "report.csv"), &object_info().version_id, HealOpts::default())
        .await;
    let error = error.expect("no two drives agree on the metadata");
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "every drive answered with a corrupt xl.meta: {error}");
    assert_eq!(result.bucket, "reports");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_intact_object_leaves_a_heal_nothing_to_repair() {
    let (set, _) = set_with_endpoints();
    let uploaded = upload(&set).await;

    let (result, error) = set
        .heal_object(&Ctx::background(), ObjectRef::new("reports", "report.csv"), &uploaded.version_id, HealOpts::default())
        .await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(result.after.drives.len(), 4);
    assert!(result.after.drives.iter().all(|drive| drive.state == DRIVE_STATE_OK));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn healing_a_delete_marker_rewrites_it_without_an_erasure_codec() {
    let (set, drives) = set_with_endpoints();
    upload(&set).await;
    let marker = set
        .delete_object("reports", "report.csv", ObjectOptions { versioned: true, ..Default::default() })
        .await
        .unwrap();
    drives[2].lose_object("reports", "report.csv");

    let (result, error) = set
        .heal_object(&Ctx::background(), ObjectRef::new("reports", "report.csv"), &marker.version_id, HealOpts::default())
        .await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(result.before.drives[2].state, DRIVE_STATE_MISSING);
    let healed = shard(&drives[2], &marker.version_id).await.unwrap();
    assert!(healed.deleted, "the marker was rewritten on the drive that lost it");
}

#[tokio::test]
async fn a_heal_refuses_an_object_whose_metadata_lost_the_block_size_quorum() {
    let version = object_info().version_id;
    let drives: Vec<_> = (0..4)
        .map(|position| {
            let mut info = object_info();
            info.data = Some(b"abcd".to_vec());
            if position > 0 {
                info.erasure.block_size += 1024;
            }
            drive_with(info, position)
        })
        .collect();
    let set = set_over(&drives);

    let (result, error) = set
        .heal_object(&Ctx::background(), ObjectRef::new("reports", "report.csv"), &version, HealOpts::default())
        .await;
    let error = error.expect("three of the four drives disagree about the block size");
    assert!(is_err_read_quorum(&error), "{error}");
    assert_eq!(result.bucket, "reports");
}

/// An upload too large to be kept inline, so a heal writes real shard files.
async fn upload_shards(set: &ErasureObjects) -> ObjectInfo {
    use crate::internal::hash;
    use s3lite_types::reloc::readers::new_put_obj_reader;
    use std::io::Cursor;

    let body = vec![7u8; 64 * 1024];
    let promised = body.len() as i64;
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(body)))),
        hash::Options {
            size: promised,
            actual_size: promised,
            ..Default::default()
        },
    )
    .unwrap();
    set.put_object(
        "reports",
        "report.csv",
        &mut new_put_obj_reader(Arc::new(reader)),
        ObjectOptions {
            versioned: true,
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_heal_that_no_target_drive_will_write_gives_up_instead_of_reporting_the_part_healed() {
    let (set, drives) = set_with_endpoints();
    let uploaded = upload_shards(&set).await;
    drives[1].lose_object("reports", "report.csv");
    drives[1].fail_next_shard_write();
    let object = ObjectRef::new("reports", "report.csv");

    let (_, error) = set
        .heal_object(&Ctx::background(), object, &uploaded.version_id, HealOpts::default())
        .await;
    let error = error.expect("a heal whose only target drive refuses every write cannot claim success");
    assert!(
        error.to_string().contains("all drives had write errors"),
        "the heal gives up on the part: {error}"
    );
    assert!(
        shard(&drives[1], &uploaded.version_id).await.is_err(),
        "the refused drive keeps no copy of the version"
    );
    assert!(
        shard(&drives[0], &uploaded.version_id).await.is_ok(),
        "the healthy copies are left alone"
    );
}

#[tokio::test]
async fn a_deep_scan_heal_reports_the_corruption_once_instead_of_healing_again() {
    use crate::admin_types::HEAL_DEEP_SCAN;

    let set = unreadable_set();
    let options = HealOpts { scan_mode: HEAL_DEEP_SCAN, ..Default::default() };

    let (result, error) = set
        .heal_object(&Ctx::background(), ObjectRef::new("reports", "report.csv"), &object_info().version_id, options)
        .await;
    let error = error.expect("a deep scan heal cannot repair a set whose every xl.meta is torn");
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "the deep scan is itself the retry of a bitrot failure, so it reports the damage: {error}");
    assert_eq!(result.bucket, "reports");
}

#[tokio::test]
async fn cleaning_abandoned_parts_waits_for_the_namespace_lock_of_the_object() {
    use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
    use std::time::Duration;

    let (mut set, _) = set_with_endpoints();
    Arc::get_mut(&mut set.deps).unwrap().operation_timeout =
        new_dynamic_timeout(Duration::from_millis(25), Duration::from_millis(10));
    let object = ObjectRef::new("reports", "report.csv");
    let lock = set.new_ns_lock(object.bucket, object.object);
    let held = lock.get_lock(&Ctx::background(), &set.deps.operation_timeout).await.unwrap();
    let release = scopeguard::guard((lock, held), |(lock, held)| lock.unlock_exclusive(held));

    let error = set
        .check_abandoned_parts(&Ctx::background(), object.bucket, object.object, &HealOpts { remove: true, ..Default::default() })
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<OperationTimedOut>().is_some(), "removing data under the object must not race a writer: {error:#}");
    drop(release);
}
