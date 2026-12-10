use super::*;

pub(crate) type Drives = Vec<Option<Arc<dyn StorageAPI>>>;

/// The endpoints of a pool of `set_count` sets over `drives`: the drives of one set follow each other, so the set
/// `set` holds the drives `set * drives_per_set .. (set + 1) * drives_per_set`.
fn pool_endpoints_sets(pool: usize, set_count: usize, drives: &Drives) -> PoolEndpoints {
    let drives_per_set = drives.len() / set_count;
    let endpoints = drives
        .iter()
        .enumerate()
        .map(|(index, drive)| {
            let mut endpoint = drive.as_ref().map_or_else(
                || new_endpoint(&format!("/data/pool-{pool}/disk-{index}")).unwrap(),
                |drive| drive.endpoint(),
            );
            endpoint.pool_idx = pool as i64;
            endpoint.set_idx = (index / drives_per_set) as i64;
            endpoint.disk_idx = index as i64;
            endpoint
        })
        .collect();
    PoolEndpoints {
        set_count,
        drives_per_set,
        endpoints: Endpoints(endpoints),
        cmd_line: format!("/data/pool-{pool}/disk-{{0...{}}}", drives.len().saturating_sub(1)),
        ..Default::default()
    }
}

fn erasure_objects(deps: Arc<ObjectLayerDeps>, pool: usize, endpoints: &PoolEndpoints, drives: Drives, set_index: usize, ns_mutex: Arc<NsLockMap>) -> Arc<ErasureObjects> {
    let first = set_index * drives.len();
    let endpoints = Endpoints(endpoints.endpoints.0[first..first + drives.len()].to_vec());
    let paths: Vec<_> = endpoints.iter().map(|endpoint| endpoint.string()).collect();
    Arc::new(ErasureObjects {
        set_drive_count: drives.len(),
        default_parity_count: 2,
        set_index,
        pool_index: pool,
        get_disks: Arc::new(move || drives.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(move || endpoints.0.clone()),
        get_endpoint_strings: Arc::new(move || paths.clone()),
        ns_mutex,
        deps,
    })
}

fn erasure_pool(deps: Arc<ObjectLayerDeps>, pool: usize, endpoints: PoolEndpoints, drives: Drives, format: FormatErasureV3, set_count: usize) -> Arc<ErasureSets> {
    let drives_per_set = drives.len() / set_count;
    let set_drives: Vec<Drives> = (0..set_count).map(|set_index| drives[set_index * drives_per_set..(set_index + 1) * drives_per_set].to_vec()).collect();
    // The sets of a single node share one lock table, as `new_erasure_sets` hands them one.
    let ns_mutex = new_ns_lock(false);
    let sets = set_drives
        .iter()
        .enumerate()
        .map(|(set_index, drives)| erasure_objects(deps.clone(), pool, &endpoints, drives.clone(), set_index, ns_mutex.clone()))
        .collect();
    let endpoint_strings = endpoints.endpoints.iter().map(|endpoint| endpoint.string()).collect();
    Arc::new(ErasureSets {
        sets,
        format,
        erasure_disks_mu: Default::default(),
        erasure_disks: parking_lot::RwLock::new(set_drives),
        erasure_lockers: Default::default(),
        erasure_lock_owner: String::new(),
        endpoint_strings,
        set_count,
        set_drive_count: drives_per_set,
        default_parity_count: 2,
        endpoints,
        pool_index: pool,
        distribution_algo: FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3.into(),
        deployment_id: [0; 16],
        last_connect_disks_op_time: Default::default(),
        deps,
    })
}

pub(crate) fn pools_with_drives(deps: Arc<ObjectLayerDeps>, groups: Vec<Drives>) -> Arc<ErasureServerPools> {
    pools_with_drives_formatted(deps, groups, Vec::new())
}

/// The same node whose pools carry the erasure format of a node that reached formatted drives: the set of a
/// pool names the id of every drive of that pool, which is how a node finds the pool, the set and the disk of a drive.
pub(crate) fn pools_with_drives_formatted(deps: Arc<ObjectLayerDeps>, groups: Vec<Drives>, formats: Vec<FormatErasureV3>) -> Arc<ErasureServerPools> {
    pools_of(deps, groups, formats, 1, false)
}

/// The node over `groups` of drives with `set_count` sets per pool, and with the lock tables of a distributed node
/// when `dist_locks` asks for them.
pub(super) fn pools_of(deps: Arc<ObjectLayerDeps>, groups: Vec<Drives>, formats: Vec<FormatErasureV3>, set_count: usize, dist_locks: bool) -> Arc<ErasureServerPools> {
    let topology = EndpointServerPools(
        groups
            .iter()
            .enumerate()
            .map(|(pool, drives)| pool_endpoints_sets(pool, set_count, drives))
            .collect(),
    );
    deps.app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    *deps.app.cells.rt.endpoints.write() = topology.clone();
    let local_drives = groups
        .iter()
        .flatten()
        .flatten()
        .filter(|drive| drive.is_local())
        .map(|drive| (drive.endpoint().string(), drive.clone()))
        .collect();
    deps.drives.replace_map(local_drives);
    deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let mut server_pools = groups
        .into_iter()
        .enumerate()
        .map(|(index, drives)| erasure_pool(deps.clone(), index, topology[index].clone(), drives, formats.get(index).cloned().unwrap_or_default(), set_count))
        .collect::<Vec<_>>();
    if dist_locks {
        lock_sets_as_a_distributed_node(&mut server_pools, &deps);
    }
    ErasureServerPools::assemble(server_pools, [0; 16], Arc::new(new_s3_peer_sys(&topology, &deps)), deps)
}

/// The lock tables of a distributed node: every set of a pool locks through one distributed lock map, over the lock
/// servers of the hosts its drives sit on. `new_erasure_sets` builds exactly this for such a node
/// (crates/s3lite-sets/src/erasure_sets/erasure_sets_init.rs:86 hands every set of a pool one distributed map, and
/// `lockers` one locker per host of the set); here a set has one host, and its locker is the in-process lock table
/// that a node hands a local endpoint (crates/s3lite-service-core/src/cmd/lowered/cmd_lock_rest_client.rs:18).
fn lock_sets_as_a_distributed_node(server_pools: &mut [Arc<ErasureSets>], deps: &ObjectLayerDeps) {
    let lock_map = new_ns_lock(true);
    for (pool_index, pool) in server_pools.iter_mut().enumerate() {
        let pool = Arc::get_mut(pool).expect("the pool of a node that was just assembled");
        let mut lockers_of_pool: SetsDsyncLockers = Vec::new();
        for (set_index, set) in pool.sets.iter_mut().enumerate() {
            let set = Arc::get_mut(set).expect("the set of a pool that was just assembled");
            let name = format!("/data/pool-{pool_index}/set-{set_index}");
            let locker: Arc<dyn NetLocker> = Arc::new(LocalLocker::new(deps.host, Box::new(move || name.clone())));
            let held = locker.clone();
            set.ns_mutex = lock_map.clone();
            set.get_lockers = Arc::new(move || (vec![locker.clone()], "test-node".to_string()));
            lockers_of_pool.push(vec![held]);
        }
        pool.erasure_lockers = lockers_of_pool;
    }
}

/// The pools of a node that reached no drive at all: every set of every pool holds only absent drives.
pub(crate) fn offline_pools(pool_count: usize, drives_per_pool: usize) -> Arc<ErasureServerPools> {
    pools_with_drives(ObjectLayerDeps::standalone(), vec![vec![None; drives_per_pool]; pool_count])
}
