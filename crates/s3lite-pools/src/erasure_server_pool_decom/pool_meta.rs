use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use crate::domain::kernel::units;
use crate::erasure_server_pool_decom::remembered_pool::RememberedPool;
use crate::erasure_server_pool_decom::pool_order::{log_save_failure, pool_order_changed};
use crate::erasure_server_pool_decom::constants::{POOL_META_FORMAT, POOL_META_NAME, POOL_META_VERSION, POOL_META_VERSION_V1};
use crate::erasure_server_pool_decom::pool_meta_corrupt::PoolMetaCorrupt;

// Go stdlib errors: Is, As




//go:generate msgp -file $GOFILE -unexported
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "poolMeta")]
pub struct PoolMeta {
    #[serde(rename = "v")]
    pub version: i32,
    #[serde(rename = "pls")]
    pub pools: Vec<PoolStatus>,

    // Value should not be saved when we have not loaded anything yet.
    #[serde(skip)]
    pub dont_save: bool,
}

impl PoolMeta {
// A decommission resumable tells us if decommission is worth
    // resuming upon restart of a cluster.
    pub fn return_resumable_pools(&self) -> Vec<PoolStatus> {
        // Neither a complete nor a canceled decommission is resumed at startup; every other one is.
        self.pools.iter().filter(|pool| pool.decommission.as_ref().is_some_and(|decommission| !decommission.complete && !decommission.canceled)).cloned().collect()
    }

// Moves the decommission of a pool to a final state when `applies` accepts its current one.
    fn finish_decommission(&mut self, index: usize, applies: impl Fn(&PoolDecommissionInfo) -> bool, finish: impl FnOnce(&mut PoolDecommissionInfo)) -> bool {
        let pool = &mut self.pools[index];
        let Some(decommission) = pool.decommission.as_mut().filter(|decommission| applies(decommission)) else {
            return false;
        };
        pool.last_update = utc_now();
        finish(decommission);
        true
    }

pub fn decommission_complete(&mut self, index: usize) -> bool {
        self.finish_decommission(index, |decommission| !decommission.complete && !decommission.canceled, |decommission| {
            decommission.complete = true;
            decommission.failed = false;
            decommission.canceled = false;
        })
    }

pub fn decommission_failed(&mut self, index: usize) -> bool {
        self.finish_decommission(index, |decommission| !decommission.failed && !decommission.canceled, |decommission| {
            decommission.start_time = time_zero();
            decommission.complete = false;
            decommission.failed = true;
            decommission.canceled = false;
        })
    }

pub fn decommission_cancel(&mut self, index: usize) -> bool {
        self.finish_decommission(index, |decommission| !decommission.canceled, |decommission| {
            decommission.start_time = time_zero();
            decommission.complete = false;
            decommission.failed = false;
            decommission.canceled = true;
        })
    }

// Whether the bucket is done in a pool that is being decommissioned; a pool without a decommission has none done.
    pub fn is_bucket_decommissioned(&self, index: usize, bucket: &str) -> bool {
        self.pools[index].decommission.as_ref().is_some_and(|decommission| decommission.is_bucket_decommissioned(bucket))
    }

// Decommission not in progress: nothing is done.
    pub fn bucket_done(&mut self, index: usize, bucket: &DecomBucketInfo) -> bool {
        self.pools[index].decommission.as_mut().is_some_and(|decommission| decommission.bucket_pop(&bucket.string()))
    }

// Decommission not in progress: nothing is tracked.
    pub fn track_current_bucket_object(&mut self, index: usize, bucket: &str, object: &str) {
        if let Some(decommission) = self.pools[index].decommission.as_mut() {
            decommission.bucket = bucket.to_string();
            decommission.object = object.to_string();
        }
    }

// Decommission not in progress: nothing is pending.
    pub fn pending_buckets(&self, index: usize) -> Vec<DecomBucketInfo> {
        let Some(decommission) = self.pools[index].decommission.as_ref() else {
            return Vec::new();
        };
        decommission.queued_buckets.iter().map(|queued| {
            let (name, prefix) = path2_bucket_object(queued);
            DecomBucketInfo { name, prefix }
        }).collect()
    }
}

impl PoolMeta {
// Queues the buckets of a pool that is being decommissioned (the caller started its decommission).
    pub fn queue_buckets(&mut self, index: usize, buckets: &[DecomBucketInfo]) {
        let decommission = self.pools[index].decommission.as_mut().expect("a pool that queues buckets is being decommissioned");
        for bucket in buckets {
            decommission.bucket_push(bucket);
        }
    }
}

impl PoolMeta {
pub fn decommission(&mut self, index: usize, space: PoolSpaceInfo) -> Result<()> {
        // Return an error when there is decommission on going - the user needs
        // to explicitly cancel it first in order to restart decommissioning again.
        if self.pools[index].decommission.as_ref().is_some_and(|decommission| !decommission.complete && !decommission.failed && !decommission.canceled) {
            return Err(anyhow::Error::new(PoolOpError::DecommissionAlreadyRunning));
        }

        let now = utc_now();
        self.pools[index].last_update = now;
        self.pools[index].decommission = Some(PoolDecommissionInfo {
            start_time: now,
            start_size: space.free,
            current_size: space.free,
            total_size: space.total,
            ..Default::default()
        });
        Ok(())
    }

pub fn is_suspended(&self, index: usize) -> bool {
        if index >= self.pools.len() {
            // We don't really know if the pool is suspended or not, since it doesn't exist.
            return false;
        }
        self.pools[index].decommission.is_some()
    }

pub fn validate(&self, pools: &[Arc<ErasureSets>]) -> bool {
        let remembered_pools: HashMap<&str, RememberedPool> = self.pools.iter().enumerate().map(|(position, pool)| {
            let completed = pool.decommission.as_ref().is_some_and(|decommission| decommission.complete);
            (pool.cmd_line.as_str(), RememberedPool { position, completed })
        }).collect();
        let specified_pools: HashMap<&str, usize> = pools.iter().enumerate().map(|(index, pool)| (pool.endpoints.cmd_line.as_str(), index)).collect();

        let mut update = false;
        // Check if specified pools need to be removed from decommissioned pool.
        for cmd_line in specified_pools.keys() {
            match remembered_pools.get(cmd_line) {
                // we do not have the pool anymore that we previously remembered, since all
                // the CLI checks out we can allow updates since we are mostly adding a pool here.
                None => update = true,
                Some(remembered) if remembered.completed => {
                    logger::log_if(&GLOBAL_CONTEXT, "decommission", anyhow!("pool({}) = {} is decommissioned, please remove from server command line", units::ordinal((remembered.position + 1) as i64), cmd_line), &[]);
                }
                Some(_) => {}
            }
        }

        // pool order is changing, its okay to allow it.
        if specified_pools.len() == remembered_pools.len() && pool_order_changed(&remembered_pools, &specified_pools) {
            update = true;
        }

        if !update {
            update = specified_pools.len() != remembered_pools.len();
        }

        update
    }

pub async fn load(&mut self, ctx: &Ctx, pool: &Arc<ErasureSets>, _pools: &[Arc<ErasureSets>]) -> Result<()> {
        let data = match read_config(ctx, pool.as_ref(), POOL_META_NAME).await {
            Ok(data) => data,
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) || is_err_object_not_found(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        if data.is_empty() {
            // Seems to be empty create a new poolMeta object.
            return Ok(());
        }
        self.decode(&data)
    }

pub fn decode(&mut self, data: &[u8]) -> Result<()> {
        if data.len() <= 4 {
            return Err(PoolMetaCorrupt("poolMeta: no data".to_string()).into());
        }
        // Read header
        let format = u16::from_le_bytes([data[0], data[1]]);
        if format != POOL_META_FORMAT {
            return Err(PoolMetaCorrupt(format!("poolMeta: unknown format: {format}")).into());
        }
        let version = u16::from_le_bytes([data[2], data[3]]);
        if version as i32 != POOL_META_VERSION {
            return Err(PoolMetaCorrupt(format!("poolMeta: unknown version: {version}")).into());
        }

        // OK, parse data.
        if let Err(error) = msgp::decode_guard("poolMeta", || self.unmarshal_msg(&data[4..]).map(|_| ())) {
            return Err(PoolMetaCorrupt(error.to_string()).into());
        }

        if self.version != POOL_META_VERSION_V1 {
            return Err(PoolMetaCorrupt(format!("unexpected pool meta version: {}", self.version)).into());
        }
        Ok(())
    }

pub fn count_item(&mut self, index: usize, size: i64, failed: bool) {
        let Some(decommission) = self.pools[index].decommission.as_mut() else {
            return;
        };
        if failed {
            decommission.items_decommission_failed += 1;
            decommission.bytes_failed += size;
        } else {
            decommission.items_decommissioned += 1;
            decommission.bytes_done += size;
        }
    }

pub async fn update_after(&mut self, ctx: &Ctx, index: usize, pools: &[Arc<ErasureSets>], duration: Duration) -> Result<bool> {
        if self.pools[index].decommission.is_none() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }
        let now = utc_now();
        let elapsed = (now - self.pools[index].last_update).to_std().unwrap_or_default();
        if elapsed < duration {
            return Ok(false);
        }
        self.pools[index].last_update = now;
        self.save(ctx, pools).await?;
        Ok(true)
    }

pub async fn save(&self, ctx: &Ctx, pools: &[Arc<ErasureSets>]) -> Result<()> {
        if self.dont_save {
            return Ok(());
        }
        let mut data: Vec<u8> = vec![0u8; 4];

        // Initialize the header.
        data[0..2].copy_from_slice(&(POOL_META_FORMAT as u16).to_le_bytes());
        data[2..4].copy_from_slice(&(POOL_META_VERSION as u16).to_le_bytes());

        let buffer = self.marshal_msg(data).expect("a pool record encodes into memory and PoolStatus::marshal_msg never fails");

        // Saves on all pools to make sure decommissioning of first pool is allowed.
        for (index, pool) in pools.iter().enumerate() {
            if let Err(error) = save_config(ctx, pool.as_ref(), POOL_META_NAME, &buffer).await {
                log_save_failure(ctx, index, &error);
                return Err(error);
            }
        }
        Ok(())
    }
}
