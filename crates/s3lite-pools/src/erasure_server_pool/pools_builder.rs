use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::config::storageclass;
use crate::domain::kernel::units;

// PoolsBuilder opens the pools of the endpoints one after the other, and checks that they belong together.
pub(super) struct PoolsBuilder<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) endpoint_server_pools: &'a EndpointServerPools,
    pub(super) deps: &'a Arc<ObjectLayerDeps>,
    pub(super) deployment_id: String,
    pub(super) common_parity_drives: usize,
    // The parity of a set of the given drive count when no storage class names one: the storage class configuration.
    pub(super) default_parity: fn(usize) -> Result<usize>,
    pub(super) deployment_id_bytes: [u8; 16],
    pub(super) server_pools: Vec<Arc<ErasureSets>>,
    pub(super) local_drives: Vec<Arc<dyn StorageAPI>>,
}

impl PoolsBuilder<'_> {
pub(super) async fn add_pool(&mut self, index: usize, endpoints: &PoolEndpoints) -> Result<()> {
        // If storage class is not set during startup, default values are used
        // -- Default for Reduced Redundancy Storage class is, parity = 2
        // -- Default for Standard Storage class is, parity = 2 - disks 4, 5
        // -- Default for Standard Storage class is, parity = 3 - disks 6, 7
        // -- Default for Standard Storage class is, parity = 4 - disks 8 to 16
        if self.common_parity_drives == 0 {
            self.common_parity_drives = (self.default_parity)(endpoints.drives_per_set)?;
        }

        if let Err(err) = storageclass::validate_parity(self.common_parity_drives as i32, endpoints.drives_per_set as i32) {
            return Err(anyhow!("parity validation returned an error: {} <- ({}, {}), for pool({})", err, self.common_parity_drives, endpoints.drives_per_set, units::ordinal(index + 1)));
        }

        let (storage_disks, format) = self.wait_for_format(index, endpoints).await?;
        if self.deployment_id.is_empty() {
            // all pools should have same deployment ID
            self.deployment_id = format.format_meta_v1.id.clone();
        }

        // Validate if users brought different DeploymentID pools.
        if self.deployment_id != format.format_meta_v1.id {
            return Err(anyhow!("all pools must have same deployment ID - expected {}, got {} for pool({})", self.deployment_id, format.format_meta_v1.id, units::ordinal(index + 1)));
        }

        let deps = self.deps;
        let pool = bootstrap_trace(&**deps, &format!("newErasureSets: initializing {} pool", units::ordinal(index + 1)), async {
            new_erasure_sets(self.ctx, ErasureSetsInit { endpoints: endpoints.clone(), storage_disks: storage_disks.clone(), format, default_parity_count: self.common_parity_drives, pool_index: index }, deps.clone()).await
        }).await;
        self.server_pools.push(pool);

        self.local_drives.extend(storage_disks.iter().flatten().filter(|storage_disk| storage_disk.is_local()).cloned());
        Ok(())
    }

async fn wait_for_format(&self, index: usize, endpoints: &PoolEndpoints) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, FormatErasureV3)> {
        let pool = FormatPool {
            first_disk: self.endpoint_server_pools.first_local(),
            endpoints: &endpoints.endpoints,
            pool_count: index + 1,
            set_count: endpoints.set_count,
            set_drive_count: endpoints.drives_per_set,
            deployment_id: &self.deployment_id,
        };
        bootstrap_trace(&**self.deps, "waitForFormatErasure: loading disks", async {
            wait_for_format_erasure(self.deps, &pool).await
        }).await
    }
}
