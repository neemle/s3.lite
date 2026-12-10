use super::*;

pub(crate) type Drives = Vec<Option<Arc<dyn StorageAPI>>>;

pub(crate) const MOVING_BUCKET: &str = "photos";
pub(crate) const MOVING_OBJECT: &str = "archive/image.jpg";
pub(crate) const MOVING_BYTES: &[u8] = b"the original photo bytes";
pub(crate) const TIERED_OBJECT: &str = "archive/tiered.jpg";
pub(crate) const MARKER_ID: &str = "439afa25-ba2d-4bfb-8de2-d67681b8f663";
pub(crate) const TIERED_ID: &str = "de6f0999-22c0-4a04-acf4-b9e862cf282f";

pub(crate) fn listing_of_removed_version(drive: usize) -> Vec<crate::MetaCacheEntry> {
    removed_version_listing(removed_archive_version(drive), None)
}

pub(crate) fn listing_of_removed_tiered_version(index: usize) -> Vec<crate::MetaCacheEntry> {
    let mut version = tiered_revision(MOVING_OBJECT);
    version.data_dir = "e1392557-e484-408a-8cd1-3bc6dea8dc00".into();
    version.erasure.index = index + 1;
    removed_version_listing(version, None)
}

pub(crate) fn transition_after_listing(index: usize, drive: &mut drive::TestDrive) {
    let mut version = tiered_revision(MOVING_OBJECT);
    version.data_dir = "930e0896-abdc-43f0-bfab-a84babff89a2".into();
    version.erasure.index = index + 1;
    let mut listed = version.clone();
    listed.transition_status.clear();
    listed.transition_tier.clear();
    listed.transitioned_obj_name.clear();
    listed.transition_version_id.clear();
    *drive.initial_walk_entries.get_mut() = Some(removed_version_listing(listed, None));
    drive.seed_versions(MOVING_BUCKET, MOVING_OBJECT, vec![version]);
}

pub(crate) fn remove_versions_after_listing(index: usize, drive: &mut drive::TestDrive) {
    let opened = removed_archive_version(index);
    let marker = crate::FileInfo {
        version_id: MARKER_ID.into(),
        volume: MOVING_BUCKET.into(),
        name: MOVING_OBJECT.into(),
        deleted: true,
        mod_time: s3lite_time::Timestamp::from_secs_nanos(1_700_086_400, 0),
        ..Default::default()
    };
    let mut listing = removed_version_listing(opened.clone(), Some(marker));
    let mut tiered = tiered_revision(TIERED_OBJECT);
    tiered.data_dir = "a079bcc4-72ef-4c92-ae5f-cec31a69b895".into();
    tiered.erasure.index = index + 1;
    let mut metadata = crate::XlMetaV2::default();
    metadata.add_version(tiered).unwrap();
    listing.push(crate::MetaCacheEntry {
        name: TIERED_OBJECT.into(),
        metadata: metadata.append_to(Vec::new()).unwrap(),
        ..Default::default()
    });
    *drive.initial_walk_entries.get_mut() = Some(listing);
    *drive.initial_version_read.get_mut() = Some(opened);
}

fn removed_archive_version(drive: usize) -> crate::FileInfo {
    let mut removed = crate::new_file_info(MOVING_OBJECT, 2, 2);
    removed.name = MOVING_OBJECT.into();
    removed.volume = MOVING_BUCKET.into();
    removed.version_id = "775d5c7e-2435-446f-aabc-c6751c95f440".into();
    removed.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    removed.data_dir = "397386aa-5c0a-47d1-a90b-657ac74ea944".into();
    removed.erasure.index = drive + 1;
    removed
}

fn removed_version_listing(version: crate::FileInfo, marker: Option<crate::FileInfo>) -> Vec<crate::MetaCacheEntry> {
    let mut metadata = crate::XlMetaV2::default();
    metadata.add_version(version).unwrap();
    if let Some(marker) = marker {
        metadata.add_version(marker).unwrap();
    }
    vec![
        crate::MetaCacheEntry {
            name: "archive/".into(),
            ..Default::default()
        },
        crate::MetaCacheEntry {
            name: MOVING_OBJECT.into(),
            metadata: metadata.append_to(Vec::new()).unwrap(),
            ..Default::default()
        },
    ]
}

pub(crate) async fn write_damaged_archive_metadata(pools: &ErasureServerPools, ctx: &s3lite_ctx::Ctx) {
    let mut metadata = crate::XlMetaV2::default();
    metadata.add_version(removed_archive_version(0)).unwrap();
    metadata.versions[0].meta = vec![0xc1];
    let buffer = metadata.append_to(Vec::new()).unwrap();
    for disk in pools.server_pools[0].sets[0].get_disks().iter().flatten() {
        disk.write_all(
            ctx,
            MOVING_BUCKET.into(),
            format!("{MOVING_OBJECT}/xl.meta"),
            buffer.clone(),
        )
        .await
        .unwrap();
    }
}

pub(crate) fn set_lifecycle(pools: &Arc<ErasureServerPools>, bucket: &str, xml: &str) {
    let lifecycle = crate::internal::bucket::lifecycle::parse_lifecycle_config(xml.as_bytes()).unwrap();
    let deps = &pools.deps;
    let metadata = Arc::new(s3lite_bucket_meta::new_bucket_metadata_sys(deps.app));
    metadata.set(
        bucket,
        crate::BucketMetadata {
            name: bucket.into(),
            lifecycle_config_xml: xml.as_bytes().to_vec(),
            lifecycle_config: Some(Arc::new(lifecycle)),
            lifecycle_config_updated_at: s3lite_time::Timestamp::now(),
            ..Default::default()
        },
    );
    deps.buckets.bucket_metadata_sys.svc_set(Some(metadata));
    let lifecycle = s3lite_ilm::new_lifecycle_sys_over(&deps.buckets.bucket_metadata_sys, deps.tele, deps.host);
    deps.ilm.set_lifecycle_sys(lifecycle.into());
    deps.infra.objects.svc_set(Some(pools.clone()));
}

pub(crate) fn enable_versioning(pools: &ErasureServerPools, bucket: &str) {
    use crate::internal::bucket::versioning;
    let registry = &pools.deps.buckets.bucket_metadata_sys;
    let (mut metadata, result) = registry.get_value(bucket);
    result.unwrap();
    metadata.versioning_config = Some(Arc::new(versioning::Versioning {
        status: versioning::ENABLED.into(),
        ..Default::default()
    }));
    registry.set(bucket, metadata);
}

pub(crate) async fn write_marker(pools: &ErasureServerPools, ctx: &s3lite_ctx::Ctx) -> crate::ObjectInfo {
    pools.server_pools[0]
        .delete_object(
            ctx,
            MOVING_BUCKET,
            MOVING_OBJECT,
            crate::ObjectOptions {
                delete_marker: true,
                versioned: true,
                version_id: MARKER_ID.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
}

pub(crate) async fn write_tiered_object(pools: &ErasureServerPools, ctx: &s3lite_ctx::Ctx) -> crate::FileInfo {
    write_tiered_revision(pools, ctx, 0, TIERED_OBJECT).await
}

pub(crate) async fn write_tiered_revision(
    pools: &ErasureServerPools,
    ctx: &s3lite_ctx::Ctx,
    pool: usize,
    object: &str,
) -> crate::FileInfo {
    let mut version = tiered_revision(object);
    for (index, disk) in pools.server_pools[pool].sets[0]
        .get_disks()
        .iter()
        .flatten()
        .enumerate()
    {
        version.erasure.index = index + 1;
        disk.write_metadata(
            ctx,
            String::new(),
            StoragePath::new(MOVING_BUCKET, object),
            version.clone(),
        )
        .await
        .unwrap();
    }
    version
}

fn tiered_revision(object: &str) -> crate::FileInfo {
    let mut version = crate::new_file_info(object, 2, 2);
    version.name = object.into();
    version.volume = MOVING_BUCKET.into();
    version.version_id = TIERED_ID.into();
    version.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    version.size = 256;
    version.data_dir = crate::must_get_uuid();
    version.transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
    version.transition_tier = "COLD".into();
    version.transitioned_obj_name = "remote-archive/0c74b22d-70ef-4f0a-8982-ff7ad8991d03".into();
    version.transition_version_id = "316dfe54-105c-447b-aa88-3512ba5d0f78".into();
    version
}

pub(crate) async fn write_expired_restore(pools: &ErasureServerPools, ctx: &s3lite_ctx::Ctx) -> crate::FileInfo {
    let mut restored = tiered_revision(TIERED_OBJECT);
    let expiry = s3lite_time::Timestamp::from_secs_nanos(1_700_086_400, 0);
    restored.metadata.insert(
        crate::internal::http::AMZ_RESTORE.into(),
        crate::completed_restore_obj(expiry).string(),
    );
    restored.is_latest = true;
    for (i, disk) in pools.server_pools[0].sets[0].get_disks().iter().flatten().enumerate() {
        restored.erasure.index = i + 1;
        let mut metadata = crate::XlMetaV2::default();
        metadata.add_version(restored.clone()).unwrap();
        let bytes = metadata.append_to(Vec::new()).unwrap();
        disk.write_all(ctx, MOVING_BUCKET.into(), format!("{TIERED_OBJECT}/xl.meta"), bytes)
            .await
            .unwrap();
    }
    restored
}

pub(crate) async fn assert_marker_moved(pools: &ErasureServerPools, ctx: &s3lite_ctx::Ctx, marker: &crate::ObjectInfo) {
    let options = crate::ObjectOptions {
        version_id: MARKER_ID.into(),
        ..Default::default()
    };
    let (info, failure) = pools.server_pools[1]
        .get_object_info_full(ctx, MOVING_BUCKET, MOVING_OBJECT, options.clone())
        .await;
    assert!(info.delete_marker, "{failure:?}");
    assert_eq!(info.version_id, MARKER_ID);
    assert_eq!(info.mod_time, marker.mod_time);
    let failure = pools.server_pools[0]
        .get_object_info(ctx, MOVING_BUCKET, MOVING_OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_version_not_found(&failure), "{failure:#}");
}

pub(crate) async fn write_moving_object(pools: &ErasureServerPools, ctx: &s3lite_ctx::Ctx) -> crate::ObjectInfo {
    write_moving_object_at(pools, ctx, s3lite_time::Timestamp::default()).await
}

pub(crate) async fn write_moving_object_at(
    pools: &ErasureServerPools,
    ctx: &s3lite_ctx::Ctx,
    modified: s3lite_time::Timestamp,
) -> crate::ObjectInfo {
    write_moving_revision(pools, ctx, 0, modified).await
}
