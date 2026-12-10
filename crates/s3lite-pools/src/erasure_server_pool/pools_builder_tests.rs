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

mod builder_boot_cases;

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

/// The storage class configuration of a node whose standard class value the configuration refuses (the double of a
/// malformed `S3LITE_STORAGE_CLASS_STANDARD`, which a unit test cannot set without racing the other boots).
fn refused_storage_class(_set_drive_count: usize) -> anyhow::Result<usize> {
    Err(anyhow::anyhow!("Invalid storage class value: Too few sections in EC"))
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
