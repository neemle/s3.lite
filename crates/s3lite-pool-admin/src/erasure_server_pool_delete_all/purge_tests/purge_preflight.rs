use super::*;

pub(super) const BUCKET: &str = "photos";
pub(super) const OBJECT: &str = "image.jpg";
pub(super) const OLD: &str = "90dbd320-3119-4d1c-9e19-c86dbdbfc887";
pub(super) const MARKER: &str = "540d5714-94f3-409b-92bf-f8f8ceea0d2b";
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

pub(super) fn written_versions(index: usize) -> Vec<FileInfo> {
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

pub(super) fn purge_fixture(with_versions: bool) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    configured_purge_fixture(with_versions, |_, _| {})
}

pub(super) fn configured_purge_fixture(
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

pub(super) fn batch_approval(version_id: &str, mod_time: Timestamp) -> ObjectOptions {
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
