//! The object layer of a node whose drives are all offline: the same pools, sets and endpoints the node assembles at
//! boot, over empty drive slots, so the pool layer can be read in a unit test without a server or a disk.
use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_types::cmd::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use std::sync::atomic::Ordering;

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
fn pools_of(deps: Arc<ObjectLayerDeps>, groups: Vec<Drives>, formats: Vec<FormatErasureV3>, set_count: usize, dist_locks: bool) -> Arc<ErasureServerPools> {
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
    writable_node_shape(pool_count, 1, drives_per_pool, configure, formatted, false, None)
}

/// The node of `writable_pools` whose listing cache asks `host` for the lifecycle, versioning and retention of a bucket,
/// as the node asks the bucket systems at boot.
pub(crate) fn listing_writable_pools(pool_count: usize, drives_per_pool: usize, host: Arc<dyn s3lite_metacache::MetacacheHost>) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    let (pools, drives, _) = writable_node_shape(pool_count, 1, drives_per_pool, &|_, _, _| {}, false, false, Some(host));
    (pools, drives)
}

/// The same node with `sets_per_pool` sets of `drives_per_set` drives in every pool, and with the lock tables of a
/// distributed node when `dist_locks` asks for them.
fn writable_node_shape(
    pool_count: usize,
    sets_per_pool: usize,
    drives_per_set: usize,
    configure: &impl Fn(usize, usize, &mut TestDrive),
    formatted: bool,
    dist_locks: bool,
    listing_host: Option<Arc<dyn s3lite_metacache::MetacacheHost>>,
) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>, Arc<TestEngine>) {
    let drives_per_pool = sets_per_pool * drives_per_set;
    let mut deps = ObjectLayerDeps::standalone();
    if let Some(host) = listing_host {
        Arc::get_mut(&mut deps).expect("the dependencies are not shared yet").metacache = s3lite_metacache::cmd::MetacacheManager::new(host);
    }
    let created = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    let volumes = vec![VolInfo { name: WRITABLE_BUCKET.into(), created, ..Default::default() }];
    let mut handles: Vec<Arc<TestDrive>> = Vec::new();
    let groups: Vec<Drives> = (0..pool_count)
        .map(|pool| {
            (0..drives_per_pool)
                .map(|disk| {
                    let mut drive = TestDrive::new(&format!("/data/pool-{pool}/disk-{disk}"));
                    drive.endpoint.pool_idx = pool as i64;
                    drive.endpoint.set_idx = (disk / drives_per_set) as i64;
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
                let ids: Vec<String> = group.iter().flatten().map(|drive| drive.get_disk_id().expect("a test drive has an id")).collect();
                let mut format = FormatErasureV3::default();
                format.erasure.sets = ids.chunks(drives_per_pool).map(|set| set.to_vec()).collect();
                format
            })
            .collect()
    } else {
        Vec::new()
    };
    let pools = pools_of(deps, groups, formats, sets_per_pool, dist_locks);
    let engine = TestEngine::install(&pools);
    pools.deps.app.infra.objects.svc_set(Some(pools.clone()));
    (pools, handles, engine)
}

/// The node of ONE pool whose sets do not share one lock table: a distributed erasure node, where every set locks
/// through the lockers of its own hosts, so the bulk delete of the node works on one set at a time. `sets` sets of
/// `drives_per_set` drives each, all of them in memory.
pub(crate) fn dist_writable_pools(sets: usize, drives_per_set: usize) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    let (pools, drives, _) = writable_node_shape(1, sets, drives_per_set, &|_, _, _| {}, false, true, None);
    (pools, drives)
}

/// The node of ONE pool of `sets` sets of `drives_per_set` drives each, as a single node builds it: the sets share one
/// local lock table.
pub(crate) fn local_sets_writable_pools(sets: usize, drives_per_set: usize) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    let (pools, drives, _) = writable_node_shape(1, sets, drives_per_set, &|_, _, _| {}, false, false, None);
    (pools, drives)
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

/// The same node whose `WRITABLE_BUCKET` carries an enabled Object Lock, exactly as a bucket made for WORM does
/// (erasure_server_pools_make_ns.rs:124-126 writes this very document into the bucket metadata). The lock rules of
/// the node are read from the bucket metadata store (pool_fixture_tests.rs:238-240), so a test that needs a WORM
/// bucket replaces the record of the bucket it writes into.
pub(crate) fn object_lock_writable_pools(pool_count: usize, drives_per_pool: usize) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>) {
    let (pools, drives) = writable_pools(pool_count, drives_per_pool);
    let stamp = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    // The store parses the lock document out of the XML when it reads a record from a drive
    // (bucket_metadata_parse_targets.rs:58) or when a configuration change is applied (update_and_parse), but `set`
    // keeps the record exactly as it is handed to it, so the parsed half of a WORM bucket is handed to it here.
    let document = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.to_vec();
    let config = crate::internal::bucket::object::lock::parse_object_lock_config(&mut std::io::Cursor::new(document.clone()))
        .expect("the enabled lock document is the one a WORM bucket carries");
    let metadata = Arc::new(s3lite_bucket_meta::new_bucket_metadata_sys(pools.deps.app));
    metadata.set(
        WRITABLE_BUCKET,
        BucketMetadata {
            name: WRITABLE_BUCKET.into(),
            created: stamp,
            object_lock_config_xml: document,
            object_lock_config: Some(Arc::new(config)),
            object_lock_config_updated_at: stamp,
            ..Default::default()
        },
    );
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(metadata));
    (pools, drives)
}
