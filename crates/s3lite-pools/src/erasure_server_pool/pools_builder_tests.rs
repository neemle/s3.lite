//! The boot of a node of pools over drives that are all in memory: the pools the command line names, the parity
//! they settle on, the deployment they must share, and the local drive map the node leaves behind.
use crate::erasure_server_pool::delete_marker::{assemble_server_pools, assemble_with_default_parity};
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_erasure::{
    cmd::new_format_erasure_v3,
    env::{EngineHost, StorageOpts},
};
use s3lite_kernel::domain::kernel::wire_json;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::{
    cmd::{Endpoint, EndpointServerPools, Endpoints, PoolEndpoints, StorageError},
    domain::types::format_meta::FORMAT_CONFIG_FILE,
};
use std::collections::HashMap;
use std::sync::{Arc, atomic::Ordering};

/// The drive factory of a node whose drives are all in memory: an endpoint is opened by its string, an endpoint no
/// drive was made for is a drive the node cannot reach, and an endpoint a test refused is answered with that error.
#[derive(Default)]
struct BootDrives {
    drives: HashMap<String, Arc<dyn StorageAPI>>,
    refused_errors: parking_lot::Mutex<HashMap<String, StorageError>>,
}

impl BootDrives {
    /// Makes the node answer the opening of `endpoint` with `error`, as a drive the node reaches but cannot use.
    fn refuse(&self, endpoint: &str, error: StorageError) {
        self.refused_errors.lock().insert(endpoint.to_string(), error);
    }
}

impl EngineHost for BootDrives {
    fn new_storage_api(&self, endpoint: Endpoint, _: StorageOpts) -> anyhow::Result<Arc<dyn StorageAPI>> {
        let name = endpoint.string();
        if let Some(error) = self.refused_errors.lock().get(&name) {
            return Err((*error).into());
        }
        self.drives
            .get(&name)
            .cloned()
            .ok_or_else(|| StorageError::DiskNotFound.into())
    }
}

/// The drives of one pool, each carrying the layout of the pool and its own place in it, as a node that already
/// owns the pool finds them on its disks.
async fn formatted_pool(ctx: &Ctx, deps: &ObjectLayerDeps, pool: usize, layout: &FormatErasureV3) -> Vec<Arc<TestDrive>> {
    let drives_per_set = layout.erasure.sets[0].len();
    let mut drives = Vec::new();
    for (set, ids) in layout.erasure.sets.iter().enumerate() {
        for (drive, id) in ids.iter().enumerate() {
            let index = set * drives_per_set + drive;
            let mut drive = TestDrive::new(&format!("/data/pool-{pool}/disk-{index}"));
            drive.endpoint.pool_idx = pool as i64;
            drive.endpoint.set_idx = set as i64;
            drive.endpoint.disk_idx = index as i64;
            drive.set_disk_id(id);
            let mut format = layout.clone();
            format.erasure.this = id.clone();
            let bytes = wire_json::to_vec(&format).expect("the layout of a pool is a document");
            drive
                .write_all(ctx, deps.sys.meta().into(), FORMAT_CONFIG_FILE.into(), bytes)
                .await
                .expect("an in-memory drive takes the format of its pool");
            drives.push(Arc::new(drive));
        }
    }
    drives
}

/// The endpoints of one pool over `drives`, in the order the command line names them.
fn pool_of(pool: usize, layout: &FormatErasureV3, drives: &[Arc<TestDrive>]) -> PoolEndpoints {
    PoolEndpoints {
        set_count: layout.erasure.sets.len(),
        drives_per_set: layout.erasure.sets[0].len(),
        endpoints: Endpoints(drives.iter().map(|drive| drive.endpoint.clone()).collect()),
        cmd_line: format!("/data/pool-{pool}/disk-{{0...{}}}", drives.len() - 1),
        ..Default::default()
    }
}

/// What a test may read and change about the node it booted.
struct Boot {
    topology: EndpointServerPools,
    deps: Arc<ObjectLayerDeps>,
    drives: Vec<Arc<TestDrive>>,
    engine: Arc<BootDrives>,
}

/// The node the command line names `layouts` pools for, every drive of every pool an in-memory drive that already
/// carries the layout of its pool.
async fn boot_of(ctx: &Ctx, layouts: &[FormatErasureV3]) -> Boot {
    let mut deps = ObjectLayerDeps::standalone();
    let mut topology = Vec::new();
    let mut opened = HashMap::new();
    let mut drives = Vec::new();
    for (pool, layout) in layouts.iter().enumerate() {
        let pool_drives = formatted_pool(ctx, &deps, pool, layout).await;
        for drive in &pool_drives {
            opened.insert(drive.endpoint.string(), Arc::clone(drive) as Arc<dyn StorageAPI>);
        }
        topology.push(pool_of(pool, layout, &pool_drives));
        drives.extend(pool_drives);
    }
    let topology = EndpointServerPools(topology);
    let engine = Arc::new(BootDrives { drives: opened, ..Default::default() });
    Arc::get_mut(&mut deps).expect("no one holds this node yet").engine = engine.clone();
    deps.app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    *deps.app.cells.rt.endpoints.write() = topology.clone();
    Boot { topology, deps, drives, engine }
}

/// The drives a pool holds for one set, in the order of the places of that set.
fn held_drives(pool: &ErasureSets, set: usize) -> Vec<Arc<dyn StorageAPI>> {
    pool.erasure_disks.read()[set].clone().into_iter().flatten().collect()
}

fn places(pool: usize, drives: usize) -> Vec<String> {
    (0..drives).map(|index| format!("/data/pool-{pool}/disk-{index}")).collect()
}

#[tokio::test]
async fn a_node_boots_two_pools_of_formatted_drives_and_registers_their_drives_as_local() {
    let ctx = Ctx::background().child();
    let first = new_format_erasure_v3(1, 4);
    let mut second = new_format_erasure_v3(1, 4);
    second.format_meta_v1.id = first.format_meta_v1.id.clone();
    let boot = boot_of(&ctx, &[first, second]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());
    let left_over = Arc::new(TestDrive::new("/data/pool-9/disk-0"));
    deps.drives.replace_map(HashMap::from([(left_over.endpoint.string(), left_over as Arc<dyn StorageAPI>)]));

    let pools = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .expect("two pools of one deployment boot as one node");

    assert_eq!(pools.server_pools.len(), 2);
    for (pool, server_pool) in pools.server_pools.iter().enumerate() {
        assert_eq!(server_pool.pool_index, pool);
        assert_eq!((server_pool.set_count, server_pool.set_drive_count), (1, 4));
        assert_eq!(server_pool.default_parity_count, 2, "the parity a node of four drive sets settles on with no storage class configured");
        let held: Vec<String> = held_drives(server_pool, 0).iter().map(|drive| drive.endpoint().string()).collect();
        assert_eq!(held, places(pool, 4), "the set of a pool holds the drives of that pool, in the order of the places");
    }
    assert_eq!(deps.drives.snapshot().len(), 8, "the local drive map of a node that is not distributed is the drives it just opened");
    assert!(deps.drives.get("/data/pool-9/disk-0").is_none(), "the map of such a node is replaced with the drives of its pools");
    ctx.cancel();
}

/// The storage class configuration of a node whose standard class value the configuration refuses (the double of a
/// malformed `S3LITE_STORAGE_CLASS_STANDARD`, which a unit test cannot set without racing the other boots).
fn refused_storage_class(_set_drive_count: usize) -> anyhow::Result<usize> {
    Err(anyhow::anyhow!("Invalid storage class value: Too few sections in EC"))
}

#[tokio::test]
async fn a_storage_class_the_configuration_refuses_stops_the_boot_before_any_drive_is_read() {
    let ctx = Ctx::background().child();
    let boot = boot_of(&ctx, &[new_format_erasure_v3(1, 4)]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());

    let error = assemble_with_default_parity(&ctx, topology, deps.clone(), refused_storage_class)
        .await
        .err()
        .expect("a node whose storage class is refused starts no pool");
    assert!(error.to_string().contains("Invalid storage class value: Too few sections in EC"), "{error:#}");
    assert!(deps.drives.snapshot().is_empty(), "a node that refuses to start registers no drive");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_whose_set_is_too_small_for_the_parity_of_the_first_pool_is_refused() {
    let ctx = Ctx::background().child();
    let boot = boot_of(&ctx, &[new_format_erasure_v3(1, 4), new_format_erasure_v3(1, 3)]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());

    let error = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .err()
        .expect("a set of three drives cannot carry the parity a node of four drive sets settled on");
    assert!(error.to_string().contains("parity 2 should be less than or equal to 1"), "{error:#}");
    assert!(error.to_string().contains("for pool(2nd)"), "{error:#}");
    assert!(deps.drives.snapshot().is_empty(), "a node that refuses to start registers no drive");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_that_brought_a_different_deployment_is_refused() {
    let ctx = Ctx::background().child();
    let first = new_format_erasure_v3(1, 4);
    let second = new_format_erasure_v3(1, 4);
    let boot = boot_of(&ctx, &[first.clone(), second.clone()]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());

    let error = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .err()
        .expect("two pools of two different deployments are not one node");
    let want = format!("all pools must have same deployment ID - expected {}, got {} for pool(2nd)", first.format_meta_v1.id, second.format_meta_v1.id);
    assert!(error.to_string().contains(&want), "{error:#}");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_whose_drives_are_all_faulty_is_refused_before_its_formats_are_read() {
    let ctx = Ctx::background().child();
    let boot = boot_of(&ctx, &[new_format_erasure_v3(1, 4)]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());
    for place in places(0, 4) {
        boot.engine.refuse(&place, StorageError::FaultyDisk);
    }

    let error = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .err()
        .expect("a node whose every drive is faulty starts no pool");
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(deps.drives.snapshot().is_empty(), "a node that opened no drive registers none");
    ctx.cancel();
}

#[tokio::test]
async fn a_distributed_node_keeps_the_drives_its_storage_server_registered() {
    let ctx = Ctx::background().child();
    let boot = boot_of(&ctx, &[new_format_erasure_v3(1, 4)]).await;
    let (topology, deps, drives) = (boot.topology, boot.deps.clone(), boot.drives);
    deps.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    // the storage server of the node has registered a drive for every place of the set it hosts; the drive of
    // place two is one that was replaced and registered again after the boot of the pools opened it
    deps.drives.reset(&[(1, 4)]);
    let mut registered: Vec<Arc<dyn StorageAPI>> = drives.iter().map(|drive| Arc::clone(drive) as Arc<dyn StorageAPI>).collect();
    let mut replacement = TestDrive::new("/data/pool-0/disk-2");
    replacement.endpoint.pool_idx = 0;
    replacement.endpoint.set_idx = 0;
    replacement.endpoint.disk_idx = 2;
    let replacement: Arc<dyn StorageAPI> = Arc::new(replacement);
    registered[2] = replacement.clone();
    for drive in &registered {
        deps.drives.register_endpoint(&drive.endpoint(), drive);
    }
    let other_pool = Arc::new(TestDrive::new("/data/pool-1/disk-0"));
    let other_pool = other_pool as Arc<dyn StorageAPI>;
    deps.drives.register_endpoint(&other_pool.endpoint(), &other_pool);

    let pools = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .expect("a distributed node boots the pools of the drives it hosts");

    assert_eq!(pools.server_pools.len(), 1);
    let held = held_drives(&pools.server_pools[0], 0);
    let names: Vec<String> = held.iter().map(|drive| drive.endpoint().string()).collect();
    assert_eq!(names, places(0, 4), "every place of the set found a formatted drive");
    assert!(std::ptr::eq(Arc::as_ptr(&held[2]), Arc::as_ptr(&replacement)), "a distributed set reads the drive registered for its place, not the one the boot of the pools opened");
    assert!(deps.drives.get("/data/pool-1/disk-0").is_some(), "a distributed node leaves the local drive map to the servers that register into it");
    ctx.cancel();
}

/// The node of two pools of one deployment, every drive formatted, and the deps it was booted with.
async fn two_formatted_pools(ctx: &Ctx) -> (Arc<ErasureServerPools>, Vec<Arc<TestDrive>>, Arc<ObjectLayerDeps>) {
    let first = new_format_erasure_v3(1, 4);
    let mut second = new_format_erasure_v3(1, 4);
    second.format_meta_v1.id = first.format_meta_v1.id.clone();
    let boot = boot_of(ctx, &[first, second]).await;
    let (topology, deps, drives) = (boot.topology, boot.deps.clone(), boot.drives);
    let pools = assemble_server_pools(ctx, topology, deps.clone()).await.expect("two pools of one deployment boot as one node");
    (pools, drives, deps)
}

#[tokio::test]
async fn the_format_of_pools_that_all_carry_it_needs_no_heal() {
    let ctx = Ctx::background().child();
    let (pools, _, _) = two_formatted_pools(&ctx).await;

    let error = pools.heal_format(&ctx, false).await.expect_err("no pool has a drive to format");

    assert!(s3lite_errkit::has(&error, &ErasureError::NoHealRequired), "{error:#}");
    ctx.cancel();
}

#[tokio::test]
async fn a_drive_that_lost_its_format_is_healed_in_its_pool_while_the_other_pool_needs_nothing() {
    let ctx = Ctx::background().child();
    let (pools, drives, deps) = two_formatted_pools(&ctx).await;
    let meta = deps.sys.meta().to_string();
    drives[1].delete(&ctx, meta.clone(), FORMAT_CONFIG_FILE.into(), Default::default()).await.expect("the format of a drive is removed");

    let looked = pools.heal_format(&ctx, true).await.expect("a dry run reports what it would heal");
    assert_eq!(looked.detail, "disk-format");
    assert_eq!((looked.disk_count, looked.set_count), (8, 2), "both pools are counted, the one that needs nothing too");
    assert_eq!(looked.before.drives.len(), 8);
    assert!(drives[1].read_all(&ctx, meta.clone(), FORMAT_CONFIG_FILE.into()).await.is_err(), "a dry run writes no format");

    let healed = pools.heal_format(&ctx, false).await.expect("the drive that lost its format is formatted again");
    assert_eq!((healed.disk_count, healed.set_count), (8, 2));
    assert!(drives[1].read_all(&ctx, meta, FORMAT_CONFIG_FILE.into()).await.is_ok(), "the format of the pool is back on the drive");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_that_cannot_open_its_drives_adds_nothing_to_the_heal_of_the_others() {
    let ctx = Ctx::background().child();
    let first = new_format_erasure_v3(1, 4);
    let mut second = new_format_erasure_v3(1, 4);
    second.format_meta_v1.id = first.format_meta_v1.id.clone();
    let boot = boot_of(&ctx, &[first, second]).await;
    let (topology, deps, engine) = (boot.topology, boot.deps.clone(), boot.engine.clone());
    let pools = assemble_server_pools(&ctx, topology, deps.clone()).await.expect("two pools of one deployment boot as one node");
    for drive in &boot.drives[..4] {
        engine.refuse(&drive.endpoint.string(), StorageError::DiskNotFound);
    }

    let healed = pools.heal_format(&ctx, false).await.expect("the second pool answers, so the node answers");

    assert_eq!((healed.disk_count, healed.set_count), (4, 1), "only the pool that opened its drives is counted");
    ctx.cancel();
}
