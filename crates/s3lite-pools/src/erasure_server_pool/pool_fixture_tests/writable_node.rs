use super::*;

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
