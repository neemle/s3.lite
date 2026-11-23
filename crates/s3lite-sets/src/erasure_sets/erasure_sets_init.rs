use crate::prelude::*;
use crate::*;
use parking_lot::RwLock as RWMutex;
use s3lite_ctx::Ctx;
use crate::internal::dsync;
use crate::erasure_sets::sets_dsync_lockers::SetsDsyncLockers;
use crate::erasure_sets::erasure_sets::ErasureSets;
use crate::erasure_sets::disk_hash::is_formatted;

// The layout of one pool that new_erasure_sets builds its sets from.
pub struct ErasureSetsInit {
    pub endpoints: PoolEndpoints,
    pub storage_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub format: FormatErasureV3,
    pub default_parity_count: usize,
    pub pool_index: usize,
}

impl ErasureSetsInit {
pub(super) fn set_count(&self) -> usize {
        self.format.erasure.sets.len()
    }

pub(super) fn set_drive_count(&self) -> usize {
        self.format.erasure.sets[0].len()
    }

// One locker per endpoint host and per erasure set.
    pub(super) fn lockers(&self, deps: &ObjectLayerDeps) -> SetsDsyncLockers {
        let mut lockers_by_host: HashMap<String, Arc<dyn dsync::NetLocker>> = HashMap::new();
        for endpoint in self.endpoints.endpoints.iter() {
            lockers_by_host.entry(endpoint.host.clone())
                .or_insert_with(|| new_lock_api(deps.app, endpoint.clone(), deps.rpc.as_ref(), deps.lock_server));
        }

        let set_drive_count = self.set_drive_count();
        (0..self.set_count()).map(|set_index| {
            let mut hosts = HashSet::new();
            self.endpoints.endpoints[set_index * set_drive_count..(set_index + 1) * set_drive_count].iter()
                .filter(|endpoint| hosts.insert(&endpoint.host))
                .map(|endpoint| lockers_by_host[&endpoint.host].clone())
                .collect()
        }).collect()
    }

// The drive of a position, or, in a distributed setup, the local drive that is registered for it.
    fn drive_at(&self, set_index: usize, drive_index: usize, deps: &ObjectLayerDeps) -> Option<Arc<dyn StorageAPI>> {
        let disk = self.storage_disks[set_index * self.set_drive_count() + drive_index].clone()?;
        if disk.is_local() && deps.node.is_dist_erasure() {
            let local_disk = deps.drives.at(DrivePos { pool: self.pool_index, set: set_index, drive: drive_index })?;
            let _ = disk.close(); // Go ignores the returned error
            return Some(local_disk);
        }
        Some(disk)
    }

// The drives that are formatted, at their positions.
    fn formatted_drives(&self, ctx: &Ctx, deps: &ObjectLayerDeps) -> Vec<Vec<Option<Arc<dyn StorageAPI>>>> {
        (0..self.set_count()).map(|set_index| {
            (0..self.set_drive_count())
                .map(|drive_index| self.drive_at(set_index, drive_index, deps).filter(|disk| is_formatted(ctx, disk.as_ref())))
                .collect()
        }).collect()
    }

// The erasure objects of a set read the drives, lockers and endpoints of the sets (which own them) through weak references.
    fn erasure_objects(&self, set_index: usize, sets: &std::sync::Weak<ErasureSets>, ns_mutex: &Arc<NsLockMap>, deps: &Arc<ObjectLayerDeps>) -> Arc<ErasureObjects> {
        let (for_disks, for_lockers, for_endpoints, for_endpoint_strings) = (sets.clone(), sets.clone(), sets.clone(), sets.clone());
        Arc::new(ErasureObjects {
            set_index,
            pool_index: self.pool_index,
            set_drive_count: self.set_drive_count(),
            default_parity_count: self.default_parity_count,
            get_disks: Arc::new(move || for_disks.upgrade().unwrap().get_disks(set_index)()),
            get_lockers: Arc::new(move || for_lockers.upgrade().unwrap().get_lockers(set_index)()),
            get_endpoints: Arc::new(move || for_endpoints.upgrade().unwrap().get_endpoints(set_index)()),
            get_endpoint_strings: Arc::new(move || for_endpoint_strings.upgrade().unwrap().get_endpoint_strings(set_index)()),
            ns_mutex: ns_mutex.clone(),
            deps: deps.clone(),
        })
    }

pub(super) fn into_erasure_sets(self, ctx: &Ctx, deps: &Arc<ObjectLayerDeps>) -> Arc<ErasureSets> {
        let erasure_disks = self.formatted_drives(ctx, deps);
        let erasure_lockers = self.lockers(deps);
        let ns_mutex = new_ns_lock(deps.node.is_dist_erasure());
        let deployment_id = *uuid::Uuid::parse_str(&self.format.format_meta_v1.id).expect("uuid.MustParse").as_bytes();

        Arc::new_cyclic(|weak| ErasureSets {
            // Initialize erasure objects for each set (getters upgrade the weak self reference).
            sets: (0..self.set_count()).map(|set_index| self.erasure_objects(set_index, weak, &ns_mutex, deps)).collect(),
            erasure_disks_mu: RWMutex::new(()),
            erasure_disks: RWMutex::new(erasure_disks),
            erasure_lockers,
            erasure_lock_owner: deps.node.local_node_name(),
            endpoint_strings: self.endpoints.endpoints.iter().map(|endpoint| endpoint.string()).collect(),
            set_count: self.set_count(),
            set_drive_count: self.set_drive_count(),
            default_parity_count: self.default_parity_count,
            distribution_algo: self.format.erasure.distribution_algo.clone(),
            deployment_id,
            pool_index: self.pool_index,
            endpoints: self.endpoints,
            format: self.format,
            last_connect_disks_op_time: parking_lot::Mutex::new(None),
            deps: deps.clone(),
        })
    }
}
