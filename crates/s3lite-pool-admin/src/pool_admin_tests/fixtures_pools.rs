use super::*;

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
