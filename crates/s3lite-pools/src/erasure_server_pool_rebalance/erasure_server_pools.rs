use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::erasure_server_pool_rebalance::rebalance_stats::RebalanceStats;
use crate::erasure_server_pool_rebalance::constants::REBAL_COMPLETED;
use crate::erasure_server_pool_rebalance::rebalance_meta::RebalanceMeta;
use crate::erasure_server_pool_rebalance::pool_space::PoolSpace;
use crate::erasure_server_pool_rebalance::initial_pool::initial_pool_stats;

#[cfg(test)]
#[path = "erasure_server_pools_tests.rs"]
mod erasure_server_pools_tests;

impl ErasureServerPools {
pub async fn load_rebalance_meta(&self, ctx: &Ctx) -> Result<()> {
        let mut meta = RebalanceMeta::default();
        match meta.load(ctx, self.server_pools[0].as_ref()).await {
            Ok(()) => {
                let _guard = self.rebal_mu.write().await;
                *self.rebal_meta.write() = Some(meta);
                let _ = self.update_rebalance_stats(ctx).await; // Go ignores the returned error
            }
            Err(error) if !s3lite_errkit::has(&error, &ConfigError::NotFound) => {
                rebalance_log_if(ctx, Some(&anyhow!("failed to load rebalance metadata, continue to restart rebalance as needed: {error}")), &[]);
            }
            Err(_) => {}
        }
        Ok(())
    }

// updates rebalance.bin from let's say 2 pool setup in the middle
    // of a rebalance, was expanded can cause z.rebalMeta to be outdated
    // due to a missing new pool. This function tries to handle this
    // scenario, albeit rare it seems to have occurred in the wild.
    //
    // since we do not explicitly disallow it, but it is okay for them
    // expand and then we continue to rebalance.
    pub async fn update_rebalance_stats(&self, ctx: &Ctx) -> Result<()> {
        let mut guard = self.rebal_meta.write();
        let Some(meta) = guard.as_mut() else {
            return Ok(()); // no rebalance is running, so there is no record to bring up to date
        };

        // find_index answers -1 for a pool only while a record is loaded and holds no statistics for it, and
        // every such pool got exactly one statistics entry: the record is up to date as soon as it names every
        // pool of this node. A pool that joins in the middle of a rebalance gets default statistics, which is
        // what lets it receive rebalanced data.
        let mut updated = false;
        while meta.pool_stats.len() < self.server_pools.len() {
            meta.pool_stats.push(Some(RebalanceStats::default()));
            updated = true;
        }
        if !updated {
            return Ok(());
        }

        let snapshot = meta.clone();
        drop(guard);
        snapshot.save(ctx, self.server_pools[0].as_ref()).await
    }

pub fn find_index(&self, index: i32) -> i32 {
        let guard = self.rebal_meta.read();
        let Some(rebal_meta) = guard.as_ref() else { return 0 };
        if index >= 0 && (index as usize) < rebal_meta.pool_stats.len() {
            return index;
        }
        -1
    }

// initRebalanceMeta initializes rebalance metadata for a new rebalance
    // operation and saves it in the object store.
    pub async fn init_rebalance_meta(&self, ctx: &Ctx, buckets: &[String]) -> Result<String> {
        let mut meta = RebalanceMeta {
            id: crate::domain::kernel::ids::short_uuid(),
            pool_stats: vec![None; self.server_pools.len()],
            ..Default::default()
        };

        // Fetch disk capacity and available space.
        let storage_info = self.storage_info(ctx, true).await;
        let spaces = self.pool_spaces(&storage_info.disks);
        let total_cap: u64 = spaces.iter().map(|space| space.total_space).sum();
        let total_free: u64 = spaces.iter().map(|space| space.available_space).sum();
        meta.percent_free_goal = total_free as f64 / total_cap as f64;

        let now = self.deps.clock.now();
        for (index, space) in spaces.iter().enumerate() {
            meta.pool_stats[index] = Some(initial_pool_stats(buckets, space, meta.percent_free_goal, now));
        }

        meta.save(ctx, self.server_pools[0].as_ref()).await?;

        let id = meta.id.clone();
        *self.rebal_meta.write() = Some(meta);
        Ok(id)
    }

// The capacity and the free space of each pool, from the drives that name a valid pool.
    fn pool_spaces(&self, disks: &[admin_types::Disk]) -> Vec<PoolSpace> {
        let mut spaces: Vec<PoolSpace> = vec![PoolSpace::default(); self.server_pools.len()];
        for disk in disks {
            // Ignore invalid.
            if disk.pool_index < 0 || spaces.len() <= disk.pool_index as usize {
                // upstream issue 16500
                continue;
            }
            spaces[disk.pool_index as usize].available_space += disk.available_space;
            spaces[disk.pool_index as usize].total_space += disk.total_space;
        }
        spaces
    }

pub fn update_pool_stats(&self, pool_idx: usize, bucket: &str, file_info: &FileInfo) {
        let mut guard = self.rebal_meta.write();

        let Some(meta) = guard.as_mut() else { return };

        meta.pool_stats[pool_idx].as_mut().unwrap().update(bucket, file_info);
    }
}

impl ErasureServerPools {
pub fn next_rebal_bucket(&self, pool_idx: usize) -> (String, bool) {
        let guard = self.rebal_meta.read();

        let Some(meta) = guard.as_ref() else {
            return (String::new(), false);
        };

        let Some(stats) = &meta.pool_stats[pool_idx] else {
            return (String::new(), false);
        };

        if stats.info.status == REBAL_COMPLETED || !stats.participating {
            return (String::new(), false);
        }

        if stats.buckets.is_empty() {
            return (String::new(), false);
        }

        (stats.buckets[0].clone(), true)
    }

pub fn bucket_rebalance_done(&self, bucket: &str, pool_idx: usize) {
        let mut guard = self.rebal_meta.write();

        let Some(rebal_meta) = guard.as_mut() else { return };

        let Some(stats) = rebal_meta.pool_stats[pool_idx].as_mut() else {
            return;
        };

        if let Some(position) = stats.buckets.iter().position(|pending| pending == bucket) {
            stats.buckets.remove(position);
            stats.rebalanced_buckets.push(bucket.to_string());
        }
    }
}
