use super::*;

const BUCKET: &str = "photos";
const NAME: &str = "album/cover";
const FIRST: &str = "00000000-0000-0000-0000-000000000011";
const NEXT: &str = "00000000-0000-0000-0000-000000000012";
const TIED: &str = "00000000-0000-0000-0000-000000000013";

fn local_set(deps: &Arc<ObjectLayerDeps>, pool_index: usize) -> Arc<ErasureObjects> {
    Arc::new(ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index,
        get_disks: Arc::new(|| panic!("group resolution must use the seeded answers")),
        get_lockers: Arc::new(|| panic!("the group read receives its lock context")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: deps.clone(),
    })
}

fn local_pools(count: usize) -> Arc<ErasureServerPools> {
    let deps = ObjectLayerDeps::standalone();
    let server_pools = (0..count).map(|pool_index| Arc::new(ErasureSets {
        sets: vec![local_set(&deps, pool_index)],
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
        pool_index,
        distribution_algo: "CRCMOD".into(),
        deployment_id: [0; 16],
        last_connect_disks_op_time: Default::default(),
        deps: deps.clone(),
    })).collect();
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
        s3_peer: Arc::new(S3PeerSys { peer_clients: Vec::new(), pools_count: count, heal: deps.heal }),
        mp_cache: Default::default(),
        deps,
        self_ref: weak.clone(),
        engine: Default::default(),
    })
}

fn object_version(version_id: &str, seconds: u64) -> FileInfo {
    FileInfo {
        volume: BUCKET.into(),
        name: NAME.into(),
        version_id: version_id.into(),
        data_dir: "00000000-0000-0000-0000-000000001011".into(),
        mod_time: *TIME_SENTINEL1970 + Duration::from_secs(seconds),
        size: 10,
        parts: vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, ..Default::default() }],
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

fn walk_entry(set: &Arc<ErasureObjects>) -> MetaCacheEntry {
    MetaCacheEntry { name: NAME.into(), listing_set: Some(set.clone()), ..Default::default() }
}

fn assert_read_quorum(error: Error) {
    let quorum = error.downcast_ref::<InsufficientReadQuorum>().expect("a listing metadata quorum error");
    assert_eq!((quorum.bucket.as_str(), quorum.object.as_str()), (BUCKET, NAME));
}

#[test]
fn a_single_pool_requires_every_walk_entry_to_match_its_hashed_set() {
    let pools = local_pools(1);
    let resolution = GroupResolution::new(&pools, BUCKET, NAME.into());
    let resident = walk_entry(&pools.server_pools[0].sets[0]);
    let setless = MetaCacheEntry { name: NAME.into(), ..Default::default() };
    resolution.check_placement(&[setless, resident]).unwrap();

    let unrelated = local_set(&pools.deps, 1);
    assert_read_quorum(resolution.check_placement(&[walk_entry(&unrelated)]).unwrap_err());
}

#[tokio::test]
async fn a_missing_walk_source_uses_the_newest_cached_copy_with_pool_order_as_tiebreaker() {
    let pools = local_pools(4);
    let mut resolution = GroupResolution::new(&pools, BUCKET, NAME.into());
    let origin = &pools.server_pools[0].sets[0];
    let first = object_version(FIRST, 1_700_000_000);
    let newest = object_version(NEXT, 1_700_000_020);
    let tied = object_version(TIED, 1_700_000_020);
    for (pool, file) in pools.server_pools.iter().zip([None, Some(first), Some(newest), Some(tied)]) {
        let key = Arc::as_ptr(&pool.sets[0]) as usize;
        resolution.reads.insert(key, ListedFile { absent: file.is_none(), file_info: file.unwrap_or_default() });
    }

    let group = [walk_entry(origin)];
    resolution.check_placement(&group).unwrap();
    let state = resolution.read_group(&group, &LockContext::default()).await.unwrap();
    assert!(state.current_only);
    assert_eq!(state.current.unwrap().version_id, NEXT);
    assert_eq!(resolution.reads.len(), 4);

    for cached in resolution.reads.values_mut() {
        cached.absent = true;
    }
    let absent = resolution.read_group(&group, &LockContext::default()).await.unwrap();
    assert!(absent.current_only);
    assert!(absent.current.is_none());
}

#[tokio::test]
async fn present_walk_sources_keep_the_group_and_a_cancelled_lock_refuses_it() {
    let pools = local_pools(1);
    let source = &pools.server_pools[0].sets[0];
    let mut resolution = GroupResolution::new(&pools, BUCKET, NAME.into());
    resolution.reads.insert(Arc::as_ptr(source) as usize, ListedFile {
        file_info: object_version(FIRST, 1_700_000_000),
        absent: false,
    });
    let group = [walk_entry(source), walk_entry(source)];
    let lock = LockContext::default();
    let state = resolution.read_group(&group, &lock).await.unwrap();
    assert!(!state.current_only);
    assert!(state.current.is_none());
    assert_eq!(resolution.reads.len(), 1);

    lock.context().cancel();
    let error = resolution.read_group(&group, &lock).await.err().expect("the listing lock was cancelled");
    assert!(s3lite_ctx::is_canceled(&error));
}

#[test]
fn encoded_metadata_and_a_seeded_set_contribute_the_same_version() {
    let pools = local_pools(1);
    let set = &pools.server_pools[0].sets[0];
    let mut resolution = GroupResolution::new(&pools, BUCKET, NAME.into());
    let mut version = object_version(FIRST, 1_700_000_000);
    let inline_data = b"cover image";
    version.data = Some(inline_data.to_vec());
    version.size = inline_data.len() as i64;
    version.parts[0].size = version.size;
    version.parts[0].actual_size = version.size;
    resolution.reads.insert(Arc::as_ptr(set) as usize, ListedFile { file_info: version.clone(), absent: false });

    let mut written = resolution.encode(version.clone()).unwrap().unwrap();
    assert!(written.reusable);
    assert_eq!(written.name, NAME);
    assert!(written.cached.is_some());
    let mut wire_metadata = XlMetaV2::default();
    wire_metadata.load(&written.metadata).unwrap();
    assert_eq!(wire_metadata.data.find(FIRST), Some(inline_data.as_slice()));
    written.cached = None;
    let from_wire = resolution.entry_versions(&mut written).unwrap();
    let from_set = resolution.entry_versions(&mut walk_entry(set)).unwrap();
    assert_eq!(from_wire.len(), 1);
    assert_eq!(from_set.len(), 1);
    assert_eq!(from_set[0].header, from_wire[0].header);
    let decoded = written.file_info(BUCKET).unwrap();
    assert_eq!((decoded.name.as_str(), decoded.version_id.as_str(), decoded.size), (NAME, FIRST, version.size));
    assert_eq!(decoded.mod_time, version.mod_time);

    let missing = &mut MetaCacheEntry { name: NAME.into(), ..Default::default() };
    assert_read_quorum(resolution.entry_versions(missing).err().expect("walk entry has no metadata"));
    let bad = FileInfo { version_id: "invalid-version".into(), ..version };
    resolution.reads.get_mut(&(Arc::as_ptr(set) as usize)).unwrap().file_info = bad.clone();
    assert_read_quorum(resolution.entry_versions(&mut walk_entry(set)).err().expect("cached version cannot be encoded"));
    assert_read_quorum(resolution.encode(bad).err().expect("version cannot be encoded"));
}
