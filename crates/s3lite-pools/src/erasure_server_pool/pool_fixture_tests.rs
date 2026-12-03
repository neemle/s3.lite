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

fn erasure_pool(deps: Arc<ObjectLayerDeps>, pool: usize, endpoints: PoolEndpoints, drives: Drives, format: FormatErasureV3) -> Arc<ErasureSets> {
    let set = erasure_objects(deps.clone(), pool, &endpoints, drives.clone());
    let endpoint_strings = endpoints.endpoints.iter().map(|endpoint| endpoint.string()).collect();
    Arc::new(ErasureSets {
        sets: vec![set],
        format,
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
    pools_with_drives_formatted(deps, groups, Vec::new())
}

/// The same node whose pools carry the erasure format of a node that reached formatted drives: the set of a
/// pool names the id of every drive of that pool, which is how a node finds the pool, the set and the disk of a drive.
pub(crate) fn pools_with_drives_formatted(deps: Arc<ObjectLayerDeps>, groups: Vec<Drives>, formats: Vec<FormatErasureV3>) -> Arc<ErasureServerPools> {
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
        .map(|(index, drives)| erasure_pool(deps.clone(), index, topology[index].clone(), drives, formats.get(index).cloned().unwrap_or_default()))
        .collect();
    ErasureServerPools::assemble(server_pools, [0; 16], Arc::new(new_s3_peer_sys(&topology, &deps)), deps)
}

/// The pools of a node that reached no drive at all: every set of every pool holds only absent drives.
pub(crate) fn offline_pools(pool_count: usize, drives_per_pool: usize) -> Arc<ErasureServerPools> {
    pools_with_drives(ObjectLayerDeps::standalone(), vec![vec![None; drives_per_pool]; pool_count])
}
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_engine_tests::TestEngine;
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};

pub(crate) const WRITABLE_BUCKET: &str = "photos";
pub(crate) const WRITABLE_OBJECT: &str = "archive/image.jpg";
pub(crate) const WRITABLE_BYTES: &[u8] = b"the bytes a client wrote";

/// The object layer of a node whose drives are all in memory and whose bucket metadata is loaded:
/// the same pools, sets and bucket services a node assembles at boot, so the write and the read of
/// an object run in a unit test without a server and without a disk.
pub(crate) fn configured_writable_pools(
    pool_count: usize,
    drives_per_pool: usize,
    configure: impl Fn(usize, usize, &mut TestDrive),
) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    let (pools, drives, _) = writable_node(pool_count, drives_per_pool, &configure, false);
    (pools, drives)
}

/// The same node together with the administration it was given, so a test can answer the calls the pool layer
/// makes to it and watch the ones it made.
pub(crate) fn configured_writable_pools_with_engine(
    pool_count: usize,
    drives_per_pool: usize,
    configure: impl Fn(usize, usize, &mut TestDrive),
) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>, Arc<TestEngine>) {
    writable_node(pool_count, drives_per_pool, &configure, false)
}

/// The node of `configured_writable_pools` whose pools also carry the erasure format of a formatted node: the one
/// set of a pool names the id of each of its drives, in the order of the disks.
pub(crate) fn formatted_writable_pools(pool_count: usize, drives_per_pool: usize) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    let (pools, drives, _) = writable_node(pool_count, drives_per_pool, &|_, _, _| {}, true);
    (pools, drives)
}

fn writable_node(
    pool_count: usize,
    drives_per_pool: usize,
    configure: &impl Fn(usize, usize, &mut TestDrive),
    formatted: bool,
) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>, Arc<TestEngine>) {
    let deps = ObjectLayerDeps::standalone();
    let created = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    let volumes = vec![VolInfo { name: WRITABLE_BUCKET.into(), created, ..Default::default() }];
    let mut handles: Vec<Arc<TestDrive>> = Vec::new();
    let groups: Vec<Drives> = (0..pool_count)
        .map(|pool| {
            (0..drives_per_pool)
                .map(|disk| {
                    let mut drive = TestDrive::new(&format!("/data/pool-{pool}/disk-{disk}"));
                    drive.endpoint.pool_idx = pool as i64;
                    drive.endpoint.set_idx = 0;
                    drive.endpoint.disk_idx = disk as i64;
                    drive.seed_volumes(&volumes);
                    configure(pool, disk, &mut drive);
                    let drive = Arc::new(drive);
                    handles.push(drive.clone());
                    Some(drive as Arc<dyn StorageAPI>)
                })
                .collect()
        })
        .collect();
    let metadata = Arc::new(s3lite_bucket_meta::new_bucket_metadata_sys(deps.app));
    for volume in &volumes {
        metadata.set(&volume.name, BucketMetadata { name: volume.name.clone(), created, ..Default::default() });
    }
    deps.buckets.bucket_metadata_sys.svc_set(Some(metadata));
    deps.buckets
        .bucket_object_lock_sys
        .svc_set(Some(Arc::new(s3lite_bucket_meta::new_bucket_object_lock_sys_over(&deps.buckets.bucket_metadata_sys))));
    deps.buckets
        .bucket_versioning_sys
        .svc_set(Some(Arc::new(s3lite_bucket_meta::new_bucket_versioning_sys_over(&deps.buckets.bucket_metadata_sys, deps.host))));
    deps.ilm.set_lifecycle_sys(s3lite_ilm::new_lifecycle_sys_over(&deps.buckets.bucket_metadata_sys, deps.tele, deps.host).into());
    let formats = if formatted {
        groups
            .iter()
            .map(|group| {
                let ids = group.iter().flatten().map(|drive| drive.get_disk_id().expect("a test drive has an id")).collect();
                let mut format = FormatErasureV3::default();
                format.erasure.sets = vec![ids];
                format
            })
            .collect()
    } else {
        Vec::new()
    };
    let pools = pools_with_drives_formatted(deps, groups, formats);
    let engine = TestEngine::install(&pools);
    pools.deps.app.infra.objects.svc_set(Some(pools.clone()));
    (pools, handles, engine)
}

/// The same node with every drive healthy.
pub(crate) fn writable_pools(pool_count: usize, drives_per_pool: usize) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    configured_writable_pools(pool_count, drives_per_pool, |_, _, _| {})
}

/// The body of a PUT as the object layer receives it: a sized hash reader over the bytes.
pub(crate) fn body_of(bytes: &[u8]) -> PutObjReader {
    let size = bytes.len() as i64;
    let reader = crate::internal::hash::new_reader(
        &Ctx::background(),
        Box::new(crate::internal::hash::PlainReader(Box::new(std::io::Cursor::new(bytes.to_vec())))),
        crate::internal::hash::Options { size, actual_size: size, ..Default::default() },
    )
    .unwrap();
    new_put_obj_reader(Arc::new(reader))
}
