use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::dsync;
use crate::pkg::console;
use s3lite_ports::ports::locking::RWLocker;
use crate::admin_types;
use crate::erasure_sets::erasure_sets::ErasureSets;
use crate::erasure_sets::drive_connector::DriveConnector;

impl ErasureSets {
/// The system directory of this deployment.
    pub fn sys(&self) -> &SysDirs {
        &self.deps.sys
    }

pub fn get_disk_map(&self) -> HashMap<Endpoint, Arc<dyn StorageAPI>> {
        let _guard = self.erasure_disks_mu.read();
        let erasure_disks = self.erasure_disks.read();

        erasure_disks.iter().take(self.set_count)
            .flat_map(|set| set.iter().take(self.set_drive_count))
            .flatten() // a missing drive is an offline drive
            .filter(|disk| disk.is_online())
            .map(|disk| (disk.endpoint(), disk.clone()))
            .collect()
    }
}

impl ErasureSets {
// Legacy returns 'true' if distribution algo is CRCMOD
    pub fn legacy(&self) -> bool {
        self.distribution_algo == FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1
    }

// An online drive that is not a re-connected one is kept as it is: a re-connected drive has no location in the
    // set topology (we verify that here based on LastConn()), and must not be put back into the erasure disks again.
    pub(super) fn keeps_drive(&self, disk: &Arc<dyn StorageAPI>) -> bool {
        if !disk.is_online() {
            return false;
        }
        if self.last_connect_disks_op_time.lock().is_none() {
            return true;
        }
        let (_, set_index, _) = disk.get_disk_loc();
        set_index != -1
    }

// connectDisks - attempt to connect all the endpoints, loads format
    // and re-arranges the disks in proper position.
    pub async fn connect_disks(self: &Arc<Self>, log: bool) {
        let _defer_last_connect = scopeguard::guard(self.clone(), |erasure_sets| {
            *erasure_sets.last_connect_disks_op_time.lock() = Some(self.deps.clock.now());
        });

        let mut handles = vec![];
        let disk_map = self.get_disk_map();
        for endpoint in self.endpoints.endpoints.iter() {
            let current_disk = disk_map.get(endpoint);
            if current_disk.is_some_and(|disk| self.keeps_drive(disk)) {
                continue;
            }
            if let Some(current_disk) = current_disk {
                // Close previous offline disk.
                let _ = current_disk.close(); // Go ignores the returned error
            }

            let connector = DriveConnector { erasure_sets: self.clone(), endpoint: endpoint.clone(), log };
            handles.push(tokio::spawn(connector.connect()));
        }

        for handle in handles {
            let _ = handle.await;
        }
    }

// monitorAndConnectEndpoints this is a monitoring loop to keep track of disconnected
    // endpoints by reconnecting them and making sure to place them into right position in
    // the set topology, this monitoring happens at a given monitoring interval.
    pub async fn monitor_and_connect_endpoints(self: Arc<Self>, ctx: Ctx, monitor_interval: Duration) {
        let jitter = self.deps.rng.next_f64();

        tokio::time::sleep(Duration::from_secs_f64(jitter)).await;

        // Pre-emptively connect the disks if possible.
        self.connect_disks(false).await;

        let mut monitor = Box::pin(tokio::time::sleep(monitor_interval));

        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = &mut monitor => {
                    if *SERVER_DEBUG_LOG {
                        console::debugln("running drive monitoring");
                    }

                    self.connect_disks(true).await;

                    // Reset the timer for next interval
                    monitor = Box::pin(tokio::time::sleep(monitor_interval));
                }
            }
        }
    }

pub fn get_lockers(self: &Arc<Self>, set_index: usize) -> Arc<dyn Fn() -> (Vec<Arc<dyn dsync::NetLocker>>, String) + Send + Sync> {
        let erasure_sets = self.clone();
        Arc::new(move || {
            let lockers: Vec<Arc<dyn dsync::NetLocker>> = erasure_sets.erasure_lockers[set_index].clone();
            (lockers, erasure_sets.erasure_lock_owner.clone())
        })
    }

pub fn get_endpoint_strings(self: &Arc<Self>, set_index: usize) -> Arc<dyn Fn() -> Vec<String> + Send + Sync> {
        let erasure_sets = self.clone();
        Arc::new(move || {
            let eps: Vec<String> = erasure_sets.endpoint_strings[set_index * erasure_sets.set_drive_count..set_index * erasure_sets.set_drive_count + erasure_sets.set_drive_count].to_vec();
            eps
        })
    }

pub fn get_endpoints(self: &Arc<Self>, set_index: usize) -> Arc<dyn Fn() -> Vec<Endpoint> + Send + Sync> {
        let erasure_sets = self.clone();
        Arc::new(move || {
            let eps: Vec<Endpoint> = erasure_sets.endpoints.endpoints[set_index * erasure_sets.set_drive_count..set_index * erasure_sets.set_drive_count + erasure_sets.set_drive_count].to_vec();
            eps
        })
    }

// GetDisks returns a closure for a given set, which provides list of disks per set.
    pub fn get_disks(self: &Arc<Self>, set_index: usize) -> Arc<dyn Fn() -> Vec<Option<Arc<dyn StorageAPI>>> + Send + Sync> {
        let erasure_sets = self.clone();
        Arc::new(move || {
            let _g = erasure_sets.erasure_disks_mu.read();
            let disks: Vec<Option<Arc<dyn StorageAPI>>> = erasure_sets.erasure_disks.read()[set_index].clone();
            disks
        })
    }
}

impl ErasureSets {
// cleanup ".trash/" folder every 5m minutes with sufficient sleep cycles, between each
    // deletes a dynamic sleeper is used with a factor of 10 ratio with max delay between
    // deletes to be 2 seconds.
    pub async fn cleanup_deleted_objects(&self, ctx: &Ctx) {
        let mut timer = Box::pin(tokio::time::sleep(self.deps.api_config.get_delete_cleanup_interval()));

        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = &mut timer => {
                    let mut futs = vec![];
                    for set in &self.sets {
                        let set = set.clone();
                        let ctx = ctx.clone();
                        futs.push(async move {
                            set.cleanup_deleted_objects(&ctx).await;
                        });
                    }
                    futures::future::join_all(futs).await;

                    // Reset for the next interval
                    timer = Box::pin(tokio::time::sleep(self.deps.api_config.get_delete_cleanup_interval()));
                }
            }
        }
    }

pub async fn cleanup_stale_uploads(&self, ctx: &Ctx) {
        let mut timer = Box::pin(tokio::time::sleep(self.deps.api_config.get_stale_uploads_cleanup_interval()));
        let changed = self.deps.infra.stale_uploads_cleanup_interval_changed_ch.1.clone();

        loop {
            let mut receiver = changed.lock().await;
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = &mut timer => {
                    drop(receiver);
                    let mut futs = vec![];
                    for set in &self.sets {
                        let set = set.clone();
                        let _ctx = ctx.clone();
                        futs.push(async move {
                            set.cleanup_stale_uploads().await;
                        });
                    }
                    futures::future::join_all(futs).await;
                }
                _ = receiver.recv() => {}
            }

            // Reset for the next interval
            timer = Box::pin(tokio::time::sleep(self.deps.api_config.get_stale_uploads_cleanup_interval()));
        }
    }
}

impl ErasureSets {
// NewNSLock - initialize a new namespace RWLocker instance.
    pub fn new_ns_lock(&self, bucket: &str, objects: impl s3lite_types::reloc::locking::NsObjects) -> Arc<dyn RWLocker> {
        self.sets[0].new_ns_lock(bucket, objects)
    }

// SetDriveCount returns the current drives per set.
    pub fn set_drive_count(&self) -> usize {
        self.set_drive_count
    }

// StorageInfo - combines output of StorageInfo across all erasure coded object sets.
    pub async fn storage_info(&self, ctx: &Ctx) -> StorageInfo {
        let mut storage_info = admin_types::StorageInfo::default();

        let futs = self.sets.iter().map(|set| async move { set.storage_info(ctx).await });
        let storage_infos: Vec<StorageInfo> = futures::future::join_all(futs).await;

        for lstorage_info in &storage_infos {
            storage_info.disks.extend(lstorage_info.disks.iter().cloned());
        }

        storage_info
    }

// StorageInfo - combines output of StorageInfo across all erasure coded object sets.
    pub async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        let mut storage_info = StorageInfo::default();

        let futs = self.sets.iter().map(|set| async move { set.local_storage_info(ctx, metrics).await });
        let storage_infos: Vec<StorageInfo> = futures::future::join_all(futs).await;

        for lstorage_info in &storage_infos {
            storage_info.disks.extend(lstorage_info.disks.iter().cloned());
        }

        storage_info
    }

// Shutdown shutsdown all erasure coded sets in parallel
    // returns error upon first error.
    pub async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        let futs = self.sets.iter().map(|set| async move { set.shutdown(ctx).await });
        let errs: Vec<Result<()>> = futures::future::join_all(futs).await;

        for error in errs {
            error?;
        }
        Ok(())
    }
}
