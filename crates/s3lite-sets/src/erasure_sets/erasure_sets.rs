use crate::prelude::*;
use crate::*;
use parking_lot::RwLock as RWMutex;
use s3lite_time::Timestamp;
use crate::erasure_sets::sets_dsync_lockers::SetsDsyncLockers;

// erasureSets implements ObjectLayer combining a static list of erasure coded
// object sets. NOTE: There is no dynamic scaling allowed or intended in
// current design.
pub struct ErasureSets {
    pub sets: Vec<Arc<ErasureObjects>>,

    // Reference format.
    pub format: FormatErasureV3,

    // erasureDisks mutex to lock erasureDisks.
    pub erasure_disks_mu: RWMutex<()>,

    // Re-ordered list of disks per set.
    // TODO(port): protected by erasureDisksMu in Go; interior RwLock here so &self methods can mutate
    pub erasure_disks: RWMutex<Vec<Vec<Option<Arc<dyn StorageAPI>>>>>,

    // Distributed locker clients.
    pub erasure_lockers: SetsDsyncLockers,

    // Distributed lock owner (constant per running instance).
    pub erasure_lock_owner: String,

    // List of endpoints provided on the command line.
    pub endpoints: PoolEndpoints,

    // String version of all the endpoints, an optimization
    // to avoid url.String() conversion taking CPU on
    // large disk setups.
    pub endpoint_strings: Vec<String>,

    // Total number of sets and the number of disks per set.
    pub set_count: usize,
    pub set_drive_count: usize,
    pub default_parity_count: usize,

    pub pool_index: usize,

    // Distribution algorithm of choice.
    pub distribution_algo: String,
    pub deployment_id: [u8; 16],

    pub last_connect_disks_op_time: parking_lot::Mutex<Option<Timestamp>>, // None == zero time

    // The shared handles of the object layer (local drive registry, lock timeouts).
    pub deps: Arc<ObjectLayerDeps>,
}

// Go: *erasureSets is passed as an objectIO (GetObjectNInfo/PutObject), e.g. to load and save rebalance metadata.
#[async_trait::async_trait]
impl ObjectIO for ErasureSets {
    fn store_sys_dirs(&self) -> &SysDirs {
        self.sys()
    }
    async fn get_object_n_info(&self, _ctx: &tokio_util::sync::CancellationToken, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        ErasureSets::get_object_n_info(self, object, request.rs.as_ref(), &request.headers, options).await
    }
    async fn put_object(&self, _ctx: &tokio_util::sync::CancellationToken, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        ErasureSets::put_object(self, object, data, options).await
    }
}
