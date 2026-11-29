use super::{DeleteAllCheck, DeleteAllMatch, DeleteAllResult, ErasureObjectsErasureServerPoolDeleteAll1};
use crate::{
    BucketObjectLockQueries, BucketVersioningQueries, ErasureServerPools, ObjectLayerDeps, ObjectOptions,
    internal::bucket::{object::lock as objectlock, versioning},
    pool_admin_test_support::{drive::TestDrive, pools_with_drives, set_lifecycle},
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_heal::HealSlots;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, StorageError, new_file_info};
use std::{collections::HashSet, sync::Arc};

const BUCKET: &str = "photos";
const OBJECT: &str = "image.jpg";
const OLD: &str = "90dbd320-3119-4d1c-9e19-c86dbdbfc887";
const MARKER: &str = "540d5714-94f3-409b-92bf-f8f8ceea0d2b";
const DATA: &str = "d02885b7-4bc2-42e0-8c8f-97d185cee6eb";

struct VersionedBucket;

s3lite_service_core::impl_hub_any!(VersionedBucket);

#[async_trait::async_trait]
impl BucketObjectLockQueries for VersionedBucket {
    async fn get_value(&self, bucket: &str) -> Result<objectlock::Retention> {
        assert_eq!(bucket, BUCKET);
        Ok(objectlock::Retention::default())
    }
}

#[async_trait::async_trait]
impl BucketVersioningQueries for VersionedBucket {
    async fn enabled(&self, bucket: &str) -> bool {
        bucket == BUCKET
    }

    async fn prefix_enabled(&self, bucket: &str, _: &str) -> bool {
        bucket == BUCKET
    }

    async fn suspended(&self, _: &str) -> bool {
        false
    }

    async fn prefix_suspended(&self, _: &str, _: &str) -> bool {
        false
    }

    async fn get_value(&self, bucket: &str) -> Result<versioning::Versioning> {
        assert_eq!(bucket, BUCKET);
        Ok(versioning::Versioning {
            status: versioning::ENABLED.into(),
            ..Default::default()
        })
    }
}

fn written_versions(index: usize) -> Vec<FileInfo> {
    let mut object = new_file_info(OBJECT, 2, 2);
    object.name = OBJECT.into();
    object.volume = BUCKET.into();
    object.version_id = OLD.into();
    object.data_dir = DATA.into();
    object.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    object.erasure.index = index + 1;
    let marker = FileInfo {
        name: OBJECT.into(),
        volume: BUCKET.into(),
        version_id: MARKER.into(),
        mod_time: Timestamp::from_secs_nanos(1_700_000_100, 0),
        deleted: true,
        ..Default::default()
    };
    vec![object, marker]
}

fn purge_fixture(with_versions: bool) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    configured_purge_fixture(with_versions, |_, _| {})
}

fn configured_purge_fixture(
    with_versions: bool,
    configure: impl Fn(usize, &mut TestDrive),
) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    let deps = ObjectLayerDeps::standalone();
    let bucket = Arc::new(VersionedBucket);
    deps.buckets.bucket_object_lock_sys.svc_set(Some(bucket.clone()));
    deps.buckets.bucket_versioning_sys.svc_set(Some(bucket));
    let disks: Vec<_> = (0..4)
        .map(|index| {
            let mut disk = TestDrive::new(&format!("/data/pool-0/disk-{index}"));
            configure(index, &mut disk);
            if with_versions {
                disk.seed_versions(BUCKET, OBJECT, written_versions(index));
            }
            Arc::new(disk)
        })
        .collect();
    let slots = disks
        .iter()
        .map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>))
        .collect();
    (pools_with_drives(deps, vec![slots]), disks)
}

fn batch_approval(version_id: &str, mod_time: Timestamp) -> ObjectOptions {
    ObjectOptions {
        delete_all_versions: true,
        delete_all_latest: Some(Arc::new(DeleteAllMatch {
            version_id: version_id.into(),
            mod_time,
        })),
        delete_all_authorize: Some(Arc::new(|_| Box::pin(async { Ok(()) }))),
        ..Default::default()
    }
}

#[tokio::test]
async fn purge_preflight_requires_every_drive_before_allowing_deletion() {
    let (pools, disks) = purge_fixture(true);
    let ctx = Ctx::background();
    let ids = HashSet::from([OLD.to_string(), MARKER.to_string()]);
    let check = DeleteAllCheck {
        ctx: &ctx,
        object: crate::ObjectRef::new(BUCKET, OBJECT),
        ids: &ids,
        lock_enabled: false,
    };
    let set = pools.server_pools[0].get_hashed_set(OBJECT);
    let checked = set.delete_all_drives(check, &mut None).await.unwrap();
    for (original, captured) in disks.iter().zip(&checked) {
        let disk: Arc<dyn StorageAPI> = original.clone();
        assert!(Arc::ptr_eq(captured.as_ref().unwrap(), &disk));
    }
    let mut slots = checked;
    slots[0] = None;
    let offline = pools_with_drives(ObjectLayerDeps::standalone(), vec![slots]);
    let set = offline.server_pools[0].get_hashed_set(OBJECT);
    let failure = set.delete_all_drives(check, &mut None).await.err().unwrap();
    assert!(crate::is_err_write_quorum(&failure), "{failure:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_purge_waits_for_bucket_retention_metadata_before_removing_any_version() {
    let (pools, disks) = purge_fixture(true);
    let unavailable = crate::pool_admin_test_support::pools_with_bucket_metadata_loading();
    pools.deps.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(
        s3lite_bucket_meta::new_bucket_object_lock_sys_over(&unavailable.deps.buckets.bucket_metadata_sys),
    )));
    let ctx = Ctx::background();
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);

    let error = pools.delete_object(&ctx, BUCKET, OBJECT, options).await.unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &crate::BucketMetadataError::BucketMetadataNotInitialized),
        "{error:#}"
    );
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_purge_refuses_a_version_whose_accepted_history_references_a_remote_tier() {
    let (pools, disks) = configured_purge_fixture(false, |index, disk| {
        let mut versions = written_versions(index);
        versions[0].transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
        versions[0].transition_tier = "COLD".into();
        versions[0].transitioned_obj_name = "tiered/image.jpg".into();
        disk.seed_versions(BUCKET, OBJECT, versions);
    });
    let ctx = Ctx::background();
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);

    let error = pools.delete_object(&ctx, BUCKET, OBJECT, options).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::DeleteAllError::DeleteAllTiered), "{error:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_purge_refuses_a_remote_reference_found_in_only_one_drive_history() {
    let (pools, disks) = configured_purge_fixture(false, |index, disk| {
        let mut versions = written_versions(index);
        if index == 0 {
            versions[0].transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
            versions[0].transition_tier = "COLD".into();
            versions[0].transitioned_obj_name = "tiered/image.jpg".into();
        }
        disk.seed_versions(BUCKET, OBJECT, versions);
    });
    let ctx = Ctx::background();
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);

    let error = pools.delete_object(&ctx, BUCKET, OBJECT, options).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::DeleteAllError::DeleteAllTiered), "{error:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[test]
fn drive_preflight_refuses_both_truncated_xl_files_and_undecodable_version_bodies() {
    let (pools, _) = purge_fixture(true);
    let set = &pools.server_pools[0].sets[0];
    let ctx = Ctx::background();
    let ids = HashSet::from([OLD.to_owned(), MARKER.to_owned()]);
    let check = DeleteAllCheck {
        ctx: &ctx,
        object: crate::ObjectRef::new(BUCKET, OBJECT),
        ids: &ids,
        lock_enabled: false,
    };
    let mut metadata = crate::XlMetaV2::default();
    for version in written_versions(0) {
        metadata.add_version(version).unwrap();
    }
    let mut truncated = metadata.append_to(Vec::new()).unwrap();
    truncated.truncate(12);
    metadata.versions[0].meta = vec![0xc1];
    let damaged_body = metadata.append_to(Vec::new()).unwrap();

    for stored in [truncated, damaged_body] {
        let raw = crate::RawFileInfo { buf: Some(stored) };
        let error = set.check_drive_history(check, Ok(&raw), &mut None).unwrap_err();
        assert!(crate::is_err_write_quorum(&error), "{error:#}");
    }
}

#[tokio::test]
async fn deleting_every_version_removes_the_oldest_first_then_the_delete_marker() {
    let (pools, disks) = purge_fixture(true);
    let ctx = Ctx::background();
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    let mut options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    options.delete_all_result = Some(result.clone());
    let latest = pools.delete_object(&ctx, BUCKET, OBJECT, options).await.unwrap();
    assert_eq!(latest.version_id, MARKER);
    assert!(latest.delete_marker);
    let result = result.lock();
    assert_eq!(
        (result.removed, result.markers, result.started, result.complete),
        (2, 1, true, true)
    );
    for disk in disks {
        assert_eq!(&*disk.deleted_versions.lock(), &[OLD, MARKER]);
    }
}

#[tokio::test]
async fn deleting_a_key_without_versions_completes_without_starting_a_purge() {
    let (pools, disks) = purge_fixture(false);
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    let mut options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    options.delete_all_result = Some(result.clone());
    let object = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap();
    assert_eq!((object.bucket.as_str(), object.name.as_str()), (BUCKET, OBJECT));
    let result = result.lock();
    assert!(result.complete);
    assert!(!result.started);
    assert_eq!(result.removed, 0);
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_changed_latest_version_refuses_the_purge_before_any_disk_is_modified() {
    let (pools, disks) = purge_fixture(true);
    let options = batch_approval(OLD, written_versions(0)[0].mod_time);
    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<crate::DeleteAllError>(),
        Some(crate::DeleteAllError::DeleteAllChanged)
    ));
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_batch_cannot_delete_an_older_version_that_its_submitter_cannot_access() {
    let (pools, disks) = purge_fixture(true);
    let mut options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    options.delete_all_authorize = Some(Arc::new(|versions| {
        Box::pin(async move {
            assert_eq!(versions.len(), 2);
            assert!(versions.iter().any(|version| version.version_id == MARKER));
            assert!(versions.iter().any(|version| version.version_id == OLD));
            anyhow::bail!("batch submitter cannot delete the older version")
        })
    }));
    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();

    assert_eq!(error.to_string(), "batch submitter cannot delete the older version");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_purge_retries_the_drive_that_temporarily_failed_after_write_quorum() {
    let (pools, disks) = purge_fixture(true);
    disks[0].delete_failures.lock().push_back(StorageError::FaultyDisk);
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap();

    for disk in disks {
        assert_eq!(&*disk.deleted_versions.lock(), &[OLD, MARKER]);
    }
}

#[tokio::test]
async fn losing_write_quorum_keeps_newer_versions_available_for_a_retry() {
    let (pools, disks) = purge_fixture(true);
    for disk in &disks[0..2] {
        disk.delete_failures.lock().push_back(StorageError::FaultyDisk);
    }
    let mut options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    options.delete_all_result = Some(result.clone());
    let failure = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();

    assert!(crate::is_err_write_quorum(&failure), "{failure:#}");
    let state = result.lock();
    assert_eq!((state.started, state.complete, state.removed), (true, false, 0));
    assert!(
        disks
            .iter()
            .all(|disk| !disk.deleted_versions.lock().contains(&MARKER.into()))
    );
}

#[tokio::test]
async fn cancellation_after_authorization_stops_a_purge_before_deleting_a_version() {
    let (pools, disks) = purge_fixture(true);
    let ctx = Ctx::background().child();
    let mut options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    let cancellation = ctx.clone();
    options.delete_all_authorize = Some(Arc::new(move |_| {
        let cancellation = cancellation.clone();
        Box::pin(async move {
            cancellation.cancel();
            Ok(())
        })
    }));
    let failure = pools.delete_object(&ctx, BUCKET, OBJECT, options).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&failure));
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

const EXPIRE_ALL: &str = r#"<LifecycleConfiguration><Rule><ID>expired-photos</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><DelMarkerExpiration><Days>1</Days></DelMarkerExpiration></Rule></LifecycleConfiguration>"#;

fn request_lifecycle_purge() -> ObjectOptions {
    ObjectOptions {
        delete_all_versions: true,
        expiration: crate::ExpirationOptions {
            expire: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn a_lifecycle_purge_checks_the_current_rule_before_removing_all_versions() {
    let (pools, disks) = purge_fixture(true);
    let retained = EXPIRE_ALL.replace("<Prefix></Prefix>", "<Prefix>keep/</Prefix>");
    set_lifecycle(&pools, BUCKET, &retained);
    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, request_lifecycle_purge())
        .await
        .unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &crate::LifecycleError::LifecycleNotApplicable),
        "{error:#}"
    );
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));

    set_lifecycle(&pools, BUCKET, EXPIRE_ALL);
    let expired = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, request_lifecycle_purge())
        .await
        .unwrap();
    assert_eq!(expired.version_id, MARKER);
    assert!(expired.delete_marker);
    for disk in disks {
        assert_eq!(&*disk.deleted_versions.lock(), &[OLD, MARKER]);
    }
}

#[tokio::test]
async fn lifecycle_expiry_of_an_already_removed_key_completes_without_a_purge() {
    let (pools, disks) = purge_fixture(false);
    set_lifecycle(&pools, BUCKET, EXPIRE_ALL);
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    let options = ObjectOptions {
        delete_all_result: Some(result.clone()),
        ..request_lifecycle_purge()
    };

    let removed = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap();

    assert_eq!(removed.name, OBJECT);
    let state = result.lock();
    assert!(state.complete);
    assert!(!state.started);
    assert_eq!(state.removed, 0);
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn lifecycle_expiry_does_not_touch_a_key_when_its_history_cannot_be_read() {
    let (pools, disks) = configured_purge_fixture(true, |index, drive| {
        if index < 2 {
            drive.raw_read_failure = Some((OBJECT.into(), StorageError::DiskAccessDenied));
        }
    });
    set_lifecycle(&pools, BUCKET, EXPIRE_ALL);

    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, request_lifecycle_purge())
        .await
        .unwrap_err();

    assert!(crate::is_err_write_quorum(&error), "{error:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn lifecycle_expiry_refuses_a_history_that_changes_between_approval_and_confirmation() {
    let (pools, disks) = purge_fixture(true);
    set_lifecycle(&pools, BUCKET, EXPIRE_ALL);
    for (index, disk) in disks.iter().enumerate() {
        let old_view = written_versions(index);
        let mut full_history = old_view.clone();
        let mut recovered = full_history[0].clone();
        recovered.version_id = "3a1b4809-ccf1-47e9-9ee8-79922ed666e2".into();
        recovered.mod_time = Timestamp::from_secs_nanos(1_699_900_000, 0);
        full_history.push(recovered);
        disk.seed_versions(BUCKET, OBJECT, full_history);
        *disk.initial_raw_versions.lock() = Some((OBJECT.into(), old_view));
    }

    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, request_lifecycle_purge())
        .await
        .unwrap_err();

    assert!(crate::is_err_write_quorum(&error), "{error:#}");
    assert!(disks.iter().all(|disk| disk.initial_raw_versions.lock().is_none()));
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_purge_refuses_an_undecodable_minority_copy_even_with_a_readable_history() {
    let (pools, disks) = configured_purge_fixture(true, |index, drive| {
        if index == 0 {
            drive.corrupt_object_metadata.push((BUCKET.into(), OBJECT.into()));
        }
    });
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    let failure = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();

    assert!(crate::is_err_write_quorum(&failure), "{failure:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn an_undecodable_history_queues_the_versions_seen_on_readable_drives_for_healing() {
    let (pools, disks) = configured_purge_fixture(true, |index, drive| {
        if index < 2 {
            drive.corrupt_object_metadata.push((BUCKET.into(), OBJECT.into()));
        }
    });
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    let failure = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_write_quorum(&failure), "{failure:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));

    let mrf = pools.deps.heal.mrf_state();
    let mut queued = mrf.op_ch_rx.lock().await;
    let ids: HashSet<_> = (0..2)
        .map(|_| {
            let operation = queued.try_recv().unwrap();
            assert_eq!((operation.bucket.as_str(), operation.object.as_str()), (BUCKET, OBJECT));
            operation.version_id
        })
        .collect();
    assert_eq!(ids, HashSet::from([OLD.into(), MARKER.into()]));
    assert!(queued.try_recv().is_err());
}

#[tokio::test]
async fn a_drive_missing_a_version_before_purge_counts_as_already_deleted() {
    for keep_marker in [false, true] {
        let (pools, disks) = configured_purge_fixture(false, |index, drive| {
            let mut history = written_versions(index);
            if index == 0 {
                history.remove(0);
                if !keep_marker {
                    history.clear();
                }
            }
            drive.seed_versions(BUCKET, OBJECT, history);
        });
        let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
        pools
            .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
            .await
            .unwrap();
        let expected: &[&str] = if keep_marker { &[MARKER] } else { &[] };
        assert_eq!(&*disks[0].deleted_versions.lock(), expected);
        assert!(
            disks[1..]
                .iter()
                .all(|disk| disk.deleted_versions.lock().as_slice() == [OLD, MARKER])
        );
    }
}

#[tokio::test]
async fn a_failed_minority_write_is_left_for_healing_after_the_retry_limit() {
    let (pools, disks) = purge_fixture(true);
    disks[0]
        .delete_failures
        .lock()
        .extend([StorageError::FaultyDisk; crate::DELETE_ALL_RETRIES + 1]);
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap();
    assert_eq!(&*disks[0].deleted_versions.lock(), &[MARKER]);
    assert!(
        disks[1..]
            .iter()
            .all(|disk| disk.deleted_versions.lock().as_slice() == [OLD, MARKER])
    );

    let mrf = pools.deps.heal.mrf_state();
    let mut queued = mrf.op_ch_rx.lock().await;
    let retry = queued.try_recv().unwrap();
    assert_eq!(retry.version_id, OLD);
    assert!(queued.try_recv().is_err());
}

#[tokio::test]
async fn a_batch_with_more_versions_than_the_budget_can_resume_with_the_latest_intact() {
    let limit = crate::DELETE_ALL_BUDGET.versions;
    let version_id = |index| format!("6ad4a1c6-2066-4e67-81a3-{index:012x}");
    let modified = |index| Timestamp::from_secs_nanos(1_700_000_000 + index as i64, 0);
    let (pools, disks) = configured_purge_fixture(false, |index, drive| {
        let template = written_versions(index).remove(0);
        let history = (0..=limit)
            .map(|revision| FileInfo {
                version_id: version_id(revision),
                mod_time: modified(revision),
                ..template.clone()
            })
            .collect();
        drive.seed_versions(BUCKET, OBJECT, history);
    });
    let ctx = Ctx::background();
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    let mut approval = batch_approval(&version_id(limit), modified(limit));
    approval.delete_all_result = Some(result.clone());
    let error = pools
        .delete_object(&ctx, BUCKET, OBJECT, approval.clone())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::DeleteAllError::DeleteAllBudget));
    assert_eq!(result.lock().removed, limit);
    assert!(!result.lock().complete);

    approval.delete_all_result = None;
    pools.delete_object(&ctx, BUCKET, OBJECT, approval).await.unwrap();
    for disk in disks {
        let deletions = disk.deleted_versions.lock();
        assert_eq!(deletions.len(), limit + 1);
        assert_eq!(deletions.last().unwrap(), &version_id(limit));
    }
}
