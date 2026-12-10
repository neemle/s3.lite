use super::*;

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

pub(crate) fn erasure_pool(deps: Arc<ObjectLayerDeps>, pool: usize, endpoints: PoolEndpoints, drives: Drives) -> Arc<ErasureSets> {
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
