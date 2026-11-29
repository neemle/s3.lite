use crate::{
    ErasureObjects, ErasureServerPools, ErasureSets, FormatErasureV3, ObjectLayerDeps, PoolAdministration, PoolMeta,
    new_ns_lock, new_pool_meta, new_s3_peer_sys,
};
use s3lite_ilm::IlmSlots;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_types::cmd::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use std::sync::{Arc, atomic::Ordering};

#[path = "drive.rs"]
pub(crate) mod drive;

type Drives = Vec<Option<Arc<dyn StorageAPI>>>;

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

pub(crate) async fn write_moving_revision(
    pools: &ErasureServerPools,
    ctx: &s3lite_ctx::Ctx,
    pool: usize,
    modified: s3lite_time::Timestamp,
) -> crate::ObjectInfo {
    let size = MOVING_BYTES.len() as i64;
    let source = crate::internal::hash::PlainReader(Box::new(MOVING_BYTES));
    let reader = crate::internal::hash::new_reader(
        ctx,
        Box::new(source),
        crate::internal::hash::Options {
            size,
            actual_size: size,
            ..Default::default()
        },
    )
    .unwrap();
    let mut data = crate::new_put_obj_reader(Arc::new(reader));
    pools.server_pools[pool]
        .put_object(
            crate::ObjectRef::new(MOVING_BUCKET, MOVING_OBJECT),
            &mut data,
            crate::ObjectOptions {
                m_time: modified,
                ..Default::default()
            },
        )
        .await
        .unwrap()
}

pub(crate) async fn assert_expired_from_pools(pools: &ErasureServerPools, ctx: &s3lite_ctx::Ctx) {
    for pool in &pools.server_pools {
        let error = pool
            .get_object_info(ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
            .await
            .unwrap_err();
        assert!(crate::is_err_object_not_found(&error), "{error:#}");
    }
}

pub(crate) const EXPIRE_ARCHIVE: &str = r#"<LifecycleConfiguration><Rule><ID>expire-old-archive</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#;
pub(crate) const EXPIRE_ALL_ARCHIVE_VERSIONS: &str = r#"<LifecycleConfiguration><Rule><ID>expire-old-archive</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter><Expiration><Days>30</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule></LifecycleConfiguration>"#;

#[derive(Default)]
pub(crate) struct RecordedEvents(pub(crate) parking_lot::Mutex<Vec<crate::EventArgs>>);

s3lite_service_core::impl_hub_any!(RecordedEvents);

impl crate::NotificationTargets for RecordedEvents {
    fn target_list(&self) -> Arc<crate::internal::event::TargetList> {
        panic!("unexpected target lookup")
    }
    fn targets(&self) -> Vec<Arc<dyn crate::internal::event::Target>> {
        panic!("unexpected target lookup")
    }
    fn get_arn_list(&self) -> Vec<String> {
        panic!("unexpected target lookup")
    }
    fn init_bucket_targets(&self) -> anyhow::Result<()> {
        panic!("unexpected target initialization")
    }
}

impl crate::NotificationRules for RecordedEvents {
    fn set(&self, _: &str, _: &crate::BucketMetadata) {
        panic!("unexpected notification configuration")
    }
    fn add_rules_map(&self, _: &str, _: crate::internal::event::RulesMap) {
        panic!("unexpected notification configuration")
    }
    fn remove_notification(&self, _: &str) {
        panic!("unexpected notification removal")
    }
    fn remove_all_bucket_targets(&self) {
        panic!("unexpected target removal")
    }
    fn deliver_entry(&self, args: crate::EventArgs) {
        self.0.lock().push(args);
    }
}

pub(crate) fn record_notifications(pools: &ErasureServerPools) -> Arc<RecordedEvents> {
    let events = Arc::new(RecordedEvents::default());
    pools.deps.notify.event_notifier.svc_set(Some(events.clone()));
    events
}

pub(crate) async fn assert_object_moved(pools: &ErasureServerPools, original: &crate::ObjectInfo) {
    let object = crate::ObjectRef::new(MOVING_BUCKET, MOVING_OBJECT);
    let headers = http::HeaderMap::new();
    let copy = pools.server_pools[1]
        .get_object_n_info(object, None, &headers, crate::ObjectOptions::default())
        .await
        .unwrap();
    let mut copy = copy;
    assert_eq!(copy.obj_info.mod_time, original.mod_time);
    assert_eq!(copy.obj_info.e_tag, original.e_tag);
    let mut bytes = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut copy, &mut bytes)
        .await
        .unwrap();
    copy.close().unwrap();
    assert_eq!(bytes, MOVING_BYTES);

    let err = pools.server_pools[0]
        .get_object_n_info(object, None, &headers, crate::ObjectOptions::default())
        .await
        .err()
        .expect("the source should have been retired");
    assert!(crate::is_err_object_not_found(&err), "{err:#}");
}

pub(crate) fn in_memory_pools(count: usize, volumes: &[s3lite_types::cmd::VolInfo]) -> Arc<ErasureServerPools> {
    configured_memory_pools(count, volumes, |_, _, _| {})
}

pub(crate) fn configured_memory_pools(
    count: usize,
    volumes: &[s3lite_types::cmd::VolInfo],
    configure: impl Fn(usize, usize, &mut drive::TestDrive),
) -> Arc<ErasureServerPools> {
    let groups = (0..count)
        .map(|pool| {
            (0..4)
                .map(|disk| {
                    let mut test_disk = drive::TestDrive::new(&format!("/data/pool-{pool}/disk-{disk}"));
                    test_disk.endpoint.pool_idx = pool as i64;
                    test_disk.endpoint.set_idx = 0;
                    test_disk.endpoint.disk_idx = disk as i64;
                    test_disk.seed_volumes(volumes);
                    configure(pool, disk, &mut test_disk);
                    Some(Arc::new(test_disk) as Arc<dyn StorageAPI>)
                })
                .collect()
        })
        .collect();
    let deps = ObjectLayerDeps::standalone();
    let bucket_metadata = Arc::new(s3lite_bucket_meta::new_bucket_metadata_sys(deps.app));
    for volume in volumes {
        bucket_metadata.set(
            &volume.name,
            crate::BucketMetadata {
                name: volume.name.clone(),
                created: volume.created,
                ..Default::default()
            },
        );
    }
    deps.buckets.bucket_metadata_sys.svc_set(Some(bucket_metadata));
    deps.buckets
        .bucket_object_lock_sys
        .svc_set(Some(Arc::new(s3lite_bucket_meta::new_bucket_object_lock_sys_over(
            &deps.buckets.bucket_metadata_sys,
        ))));
    deps.buckets
        .bucket_versioning_sys
        .svc_set(Some(Arc::new(s3lite_bucket_meta::new_bucket_versioning_sys_over(
            &deps.buckets.bucket_metadata_sys,
            deps.host,
        ))));
    let lifecycle = s3lite_ilm::new_lifecycle_sys_over(&deps.buckets.bucket_metadata_sys, deps.tele, deps.host);
    deps.ilm.set_lifecycle_sys(lifecycle.into());
    let pools = pools_with_drives(deps, groups);
    pools.deps.app.infra.objects.svc_set(Some(pools.clone()));
    pools
}

pub(crate) fn offline_pools(count: usize) -> Arc<ErasureServerPools> {
    pools_with_drives(ObjectLayerDeps::standalone(), vec![vec![None; 4]; count])
}

pub(crate) fn pools_with_bucket_metadata_loading() -> Arc<ErasureServerPools> {
    let pools = offline_pools(1);
    pools.deps.infra.objects.svc_set(Some(pools.clone()));
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(
        s3lite_bucket_meta::new_bucket_metadata_sys(pools.deps.app),
    )));
    pools
}

pub(crate) fn pool_endpoints(pool: usize, drives: &Drives) -> PoolEndpoints {
    let endpoints = drives
        .iter()
        .enumerate()
        .map(|(index, drive)| {
            let mut endpoint = drive.as_ref().map_or_else(
                || new_endpoint(&format!("/data/pool-{pool}/disk-{index}")).unwrap(),
                |drive| drive.endpoint(),
            );
            endpoint.pool_idx = pool as i64;
            endpoint.disk_idx = index as i64;
            endpoint
        })
        .collect();
    PoolEndpoints {
        set_count: 1,
        drives_per_set: drives.len(),
        endpoints: Endpoints(endpoints),
        cmd_line: format!("/data/pool-{pool}/disk-{{0...3}}"),
        ..Default::default()
    }
}

fn erasure_objects(
    deps: Arc<ObjectLayerDeps>,
    pool: usize,
    endpoints: &PoolEndpoints,
    drives: Drives,
) -> Arc<ErasureObjects> {
    let endpoints = endpoints.endpoints.clone();
    let paths: Vec<_> = endpoints.iter().map(|endpoint| endpoint.string()).collect();
    Arc::new(ErasureObjects {
        set_drive_count: drives.len(),
        default_parity_count: 2,
        set_index: 0,
        pool_index: pool,
        get_disks: Arc::new(move || drives.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(move || endpoints.0.clone()),
        get_endpoint_strings: Arc::new(move || paths.clone()),
        ns_mutex: new_ns_lock(false),
        deps,
    })
}

fn erasure_pool(deps: Arc<ObjectLayerDeps>, pool: usize, endpoints: PoolEndpoints, drives: Drives) -> Arc<ErasureSets> {
    let set = erasure_objects(deps.clone(), pool, &endpoints, drives.clone());
    let endpoint_strings = endpoints.endpoints.iter().map(|endpoint| endpoint.string()).collect();
    Arc::new(ErasureSets {
        sets: vec![set],
        format: FormatErasureV3::default(),
        erasure_disks_mu: Default::default(),
        erasure_disks: parking_lot::RwLock::new(vec![drives]),
        erasure_lockers: Default::default(),
        erasure_lock_owner: String::new(),
        endpoint_strings,
        set_count: 1,
        set_drive_count: endpoints.drives_per_set,
        default_parity_count: 2,
        endpoints,
        pool_index: pool,
        distribution_algo: crate::FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3.into(),
        deployment_id: [0; 16],
        last_connect_disks_op_time: Default::default(),
        deps,
    })
}

pub(crate) fn pools_with_drives(deps: Arc<ObjectLayerDeps>, groups: Vec<Drives>) -> Arc<ErasureServerPools> {
    let topology = EndpointServerPools(
        groups
            .iter()
            .enumerate()
            .map(|(pool, drives)| pool_endpoints(pool, drives))
            .collect(),
    );
    deps.app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    *deps.app.cells.rt.endpoints.write() = topology.clone();
    let local_drives = groups
        .iter()
        .flatten()
        .flatten()
        .filter(|disk| disk.is_local())
        .map(|disk| (disk.endpoint().string(), disk.clone()))
        .collect();
    deps.drives.replace_map(local_drives);
    deps.notify.notification_sys.svc_set(Some(Arc::new(crate::NoPeers)));
    let server_pools = groups
        .into_iter()
        .enumerate()
        .map(|(index, drives)| erasure_pool(deps.clone(), index, topology[index].clone(), drives))
        .collect();
    assembled_pools(deps, &topology, server_pools)
}

fn assembled_pools(
    deps: Arc<ObjectLayerDeps>,
    topology: &EndpointServerPools,
    server_pools: Vec<Arc<ErasureSets>>,
) -> Arc<ErasureServerPools> {
    let s3_peer = Arc::new(new_s3_peer_sys(topology, &deps));
    let pools = Arc::new_cyclic(|weak| ErasureServerPools {
        pool_meta_mutex: Default::default(),
        pool_meta: Default::default(),
        rebal_mu: Default::default(),
        rebal_meta: Default::default(),
        rebal_cancel: Default::default(),
        deployment_id: [0; 16],
        distribution_algo: crate::FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3.into(),
        server_pools,
        decommission_cancelers: parking_lot::Mutex::new(vec![None; topology.len()]),
        s3_peer,
        mp_cache: Default::default(),
        deps,
        self_ref: weak.clone(),
        engine: Default::default(),
    });
    *pools.pool_meta.write() = new_pool_meta(&pools, &PoolMeta::default());
    pools.install_engine(Arc::new(PoolAdministration::new(&pools)));
    pools
}
