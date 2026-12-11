use super::*;

pub(super) const BUCKET: &str = "photos";
pub(super) const COVER: &str = "album/cover";
pub(super) const FIRST_VERSION: &str = "00000000-0000-0000-0000-000000000011";
pub(super) const NEXT_VERSION: &str = "00000000-0000-0000-0000-000000000012";

pub(super) fn file(name: &str, version: &str, modified: u64) -> FileInfo {
    FileInfo {
        volume: BUCKET.into(),
        name: name.into(),
        version_id: version.into(),
        data_dir: "e36c37fd-101c-4394-a8c2-b5b8d3658304".into(),
        mod_time: *TIME_SENTINEL1970 + Duration::from_secs(modified),
        size: 12,
        parts: vec![ObjectPartInfo {
            number: 1,
            size: 12,
            actual_size: 12,
            ..Default::default()
        }],
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            index: 1,
            block_size: 1 << 20,
            distribution: vec![1, 2, 3, 4],
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(super) async fn walk_bytes(entries: &[FileInfo]) -> Arc<Vec<u8>> {
    let sink = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(sink.clone()), 0);
    let entries = entries
        .iter()
        .map(|file| {
            let mut xl_meta = XlMetaV2::default();
            xl_meta.add_version(file.clone()).unwrap();
            MetaCacheEntry {
                name: file.name.clone(),
                metadata: xl_meta.append_to(Vec::new()).unwrap(),
                ..Default::default()
            }
        })
        .collect();
    writer.write(entries).await.unwrap();
    writer.close().await.unwrap();
    Arc::new(sink.0.lock().unwrap().clone())
}

fn pool_set(index: usize, deps: &Arc<ObjectLayerDeps>, disk: Arc<ListingDisk>) -> Arc<ErasureSets> {
    let disk: Arc<dyn StorageAPI> = disk;
    let set = Arc::new(ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: index,
        get_disks: Arc::new(move || vec![Some(disk.clone()); 4]),
        get_lockers: Arc::new(|| panic!("local set does not consult remote lockers")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: deps.clone(),
    });
    erasure_set(index, deps, set)
}

fn erasure_set(index: usize, deps: &Arc<ObjectLayerDeps>, set: Arc<ErasureObjects>) -> Arc<ErasureSets> {
    Arc::new(ErasureSets {
        sets: vec![set],
        format: Default::default(),
        erasure_disks_mu: Default::default(),
        erasure_disks: Default::default(),
        erasure_lockers: Vec::new(),
        erasure_lock_owner: String::new(),
        endpoints: Default::default(),
        endpoint_strings: Vec::new(),
        set_count: 1,
        set_drive_count: 4,
        default_parity_count: 2,
        pool_index: index,
        distribution_algo: "CRCMOD".into(),
        deployment_id: [0; 16],
        last_connect_disks_op_time: Default::default(),
        deps: deps.clone(),
    })
}

pub(super) fn pools_with_disks(disks: Vec<Arc<ListingDisk>>) -> Arc<ErasureServerPools> {
    pools_with_topology(disks, |_| {})
}

pub(super) fn pools_with_topology(
    disks: Vec<Arc<ListingDisk>>,
    configure: impl FnOnce(&mut [Arc<ErasureSets>]),
) -> Arc<ErasureServerPools> {
    let deps = ObjectLayerDeps::standalone();
    deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let pools_count = disks.len();
    deps.drives.replace_map(
        disks
            .iter()
            .enumerate()
            .map(|(index, disk)| (index.to_string(), disk.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    let local_peer = Arc::new(LocalPeerS3Client {
        node: s3lite_types::cmd::Node {
            is_local: true,
            ..Default::default()
        },
        pools: (0..pools_count as i64).collect::<Vec<_>>().into(),
        drives: deps.drives.clone(),
        sys: deps.sys.clone(),
    });
    let mut server_pools: Vec<_> = disks
        .into_iter()
        .enumerate()
        .map(|(index, disk)| pool_set(index, &deps, disk))
        .collect();
    configure(&mut server_pools);
    Arc::new_cyclic(|weak| ErasureServerPools {
        pool_meta_mutex: Default::default(),
        pool_meta: Default::default(),
        rebal_mu: Default::default(),
        rebal_meta: Default::default(),
        rebal_cancel: Default::default(),
        deployment_id: [0; 16],
        distribution_algo: "CRCMOD".into(),
        server_pools,
        decommission_cancelers: Default::default(),
        s3_peer: Arc::new(S3PeerSys {
            peer_clients: vec![local_peer],
            pools_count,
            heal: deps.heal,
        }),
        mp_cache: Default::default(),
        deps,
        self_ref: weak.clone(),
        engine: Default::default(),
    })
}

pub(super) fn listing_disk(file: Option<FileInfo>, walk: Option<Arc<Vec<u8>>>) -> Arc<ListingDisk> {
    Arc::new(ListingDisk {
        file,
        walk,
        read_error: StorageError::FileNotFound,
        has_volume: true,
        has_space: true,
        cache_writes: None,
        walk_limit: None,
        cancel_during_read: None,
    })
}

pub(super) fn listing_options() -> ListPathOptions {
    ListPathOptions {
        bucket: BUCKET.into(),
        limit: 4,
        ..Default::default()
    }
}

pub(super) fn walked(pools: &ErasureServerPools, pool: usize) -> MetaCacheEntry {
    MetaCacheEntry {
        name: COVER.into(),
        listing_set: Some(pools.server_pools[pool].sets[0].clone()),
        reusable: true,
        ..Default::default()
    }
}

#[tokio::test]
async fn a_walk_entry_is_resolved_against_the_current_version() {
    let current = file(COVER, NEXT_VERSION, 1_700_000_010);
    let disk = listing_disk(Some(current), None);
    let pools = pools_with_disks(vec![disk]);

    let mut resolved = pools
        .resolve_listing_group(&Ctx::background(), BUCKET, vec![walked(&pools, 0)])
        .await
        .unwrap()
        .expect("the object still exists");

    assert_eq!(resolved.name, COVER);
    assert_eq!(resolved.xlmeta().unwrap().versions.len(), 1);
    assert_eq!(
        resolved.file_info_versions(BUCKET).unwrap().versions[0].version_id,
        NEXT_VERSION
    );
}

#[tokio::test]
async fn an_absent_source_uses_the_other_pools_current_copy_or_omits_a_deleted_object() {
    let origin = listing_disk(None, None);
    let existing = listing_disk(Some(file(COVER, NEXT_VERSION, 1_700_000_010)), None);
    let pools = pools_with_disks(vec![origin.clone(), origin.clone(), existing]);
    let ctx = Ctx::background();

    let mut resolved = pools
        .resolve_listing_group(&ctx, BUCKET, vec![walked(&pools, 0), walked(&pools, 1)])
        .await
        .unwrap()
        .expect("migration left a live copy in another pool");
    assert_eq!(
        resolved.file_info_versions(BUCKET).unwrap().versions[0].version_id,
        NEXT_VERSION
    );

    let no_copies = pools_with_disks(vec![origin.clone(), origin]);
    let resolved = no_copies
        .resolve_listing_group(&ctx, BUCKET, vec![walked(&no_copies, 0)])
        .await
        .unwrap();
    assert!(resolved.is_none(), "a stale walk cannot resurrect a deleted object");
}

#[tokio::test]
async fn a_canceled_migration_lookup_does_not_return_the_replacement() {
    let ctx = Ctx::background();
    let mut destination = listing_disk(Some(file(COVER, NEXT_VERSION, 1_700_000_010)), None);
    Arc::get_mut(&mut destination).unwrap().cancel_during_read = Some(ctx.clone());
    let pools = pools_with_disks(vec![listing_disk(None, None), destination]);

    let group = vec![walked(&pools, 0)];
    let result = pools.resolve_listing_group(&ctx, BUCKET, group).await;

    let error = result.err().expect("a canceled read lock cannot authorize recovered metadata");
    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert!(pools.server_pools[0].sets[0].ns_mutex.lock_map.lock().is_empty());
}

#[tokio::test]
async fn a_single_pool_does_not_recover_a_walk_from_the_wrong_set() {
    let pools = pools_with_topology(vec![listing_disk(None, None)], |pools| {
        let pool = Arc::get_mut(&mut pools[0]).unwrap();
        let mut second_set = (*pool.sets[0]).clone();
        second_set.set_index = 1;
        pool.sets.push(Arc::new(second_set));
        pool.set_count = 2;
    });
    let pool = &pools.server_pools[0];
    let wrong_set = 1 - pool.get_hashed_set_index(COVER) as usize;
    let group = vec![MetaCacheEntry {
        name: COVER.into(),
        listing_set: Some(pool.sets[wrong_set].clone()),
        ..Default::default()
    }];

    let result = pools.resolve_listing_group(&Ctx::background(), BUCKET, group).await;

    let error = result.err().expect("wrong placement cannot prove object absence");
    let quorum = error.downcast_ref::<InsufficientReadQuorum>().unwrap();
    assert_eq!((&*quorum.bucket, &*quorum.object), (BUCKET, COVER));
}
