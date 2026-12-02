//! The object layer of a node whose drives are all offline: the same pools, sets and endpoints the node assembles at
//! boot, over empty drive slots, so the pool layer can be read in a unit test without a server or a disk.
use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use std::sync::atomic::Ordering;

pub(crate) type Drives = Vec<Option<Arc<dyn StorageAPI>>>;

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
        cmd_line: format!("/data/pool-{pool}/disk-{{0...{}}}", drives.len().saturating_sub(1)),
        ..Default::default()
    }
}

fn erasure_objects(deps: Arc<ObjectLayerDeps>, pool: usize, endpoints: &PoolEndpoints, drives: Drives) -> Arc<ErasureObjects> {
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
        distribution_algo: FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3.into(),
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
        .filter(|drive| drive.is_local())
        .map(|drive| (drive.endpoint().string(), drive.clone()))
        .collect();
    deps.drives.replace_map(local_drives);
    deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let server_pools = groups
        .into_iter()
        .enumerate()
        .map(|(index, drives)| erasure_pool(deps.clone(), index, topology[index].clone(), drives))
        .collect();
    ErasureServerPools::assemble(server_pools, [0; 16], Arc::new(new_s3_peer_sys(&topology, &deps)), deps)
}

/// The pools of a node that reached no drive at all: every set of every pool holds only absent drives.
pub(crate) fn offline_pools(pool_count: usize, drives_per_pool: usize) -> Arc<ErasureServerPools> {
    pools_with_drives(ObjectLayerDeps::standalone(), vec![vec![None; drives_per_pool]; pool_count])
}