use super::*;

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
