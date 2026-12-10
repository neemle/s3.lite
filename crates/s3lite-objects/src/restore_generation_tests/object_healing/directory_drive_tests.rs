use super::*;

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
