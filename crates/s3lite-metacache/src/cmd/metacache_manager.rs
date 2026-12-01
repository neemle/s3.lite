//! PORT OF go-src/cmd/metacache-manager.go (210 lines)
#![warn(unused_must_use)]
use crate::cmd::metacache::{
    METACACHE_MAX_RUNNING_AGE, SCAN_STATE_ERROR, SCAN_STATE_NONE, SCAN_STATE_STARTED,
    SCAN_STATE_SUCCESS,
};
use crate::cmd::metacache_bucket::{BucketMetacache, new_bucket_metacache};
use crate::cmd::metacache_set::ListPathOptions;
use crate::host::MetacacheHost;
use crate::peer::MetacachePeerRef;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_types::cmd::storage_errors::StorageError;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_ctx::Ctx;
use super::metacache::Metacache;
use crate::peer::MetacachePeer;
use tokio::sync::RwLock;

#[cfg(test)]
#[path = "metacache_saver_shutdown_tests.rs"]
mod shutdown_tests;

#[cfg(test)]
#[path = "metacache_manager_tests.rs"]
mod tests;

// TODO(port): Go keeps buckets/trash as fields guarded by mu; here mu owns them.
pub(crate) struct MetacacheManagerInner {
    // One slot per bucket; the index of a bucket is created once, by whoever asks first.
    pub buckets: HashMap<String, Arc<tokio::sync::OnceCell<Arc<BucketMetacache>>>>,
    pub trash: HashMap<String, Metacache>, // Recently deleted lists.
}

// metacacheManager is the *local* manager for this peer (one per object layer, built over its host).
// It should never be used directly since buckets are
// distributed deterministically.
// Therefore no cluster locks are required.
pub struct MetacacheManager {
    pub(crate) mu: RwLock<MetacacheManagerInner>,
    pub init: std::sync::Once,
    // What the caches read from the server (object layer readiness, debug switch, whole-prefix delete).
    pub host: Arc<dyn MetacacheHost>,
}

pub const METACACHE_MAX_ENTRIES: usize = 5000;

impl MetacacheManager {
    // new builds an empty manager over `host`; the saver starts with the first use.
    pub fn new(host: Arc<dyn MetacacheHost>) -> Arc<Self> {
        Arc::new(MetacacheManager {
            mu: RwLock::new(MetacacheManagerInner {
                buckets: HashMap::new(),
                trash: HashMap::new(),
            }),
            init: std::sync::Once::new(),
            host,
        })
    }

    // host is what the caches of this manager read from the server.
    pub fn host(&self) -> Arc<dyn MetacacheHost> {
        self.host.clone()
    }

    // local_peer is this manager as the peer that owns a listing (Go: a nil *peerRESTClient).
    pub fn local_peer(self: &Arc<Self>) -> MetacachePeerRef {
        Arc::new(LocalMetacachePeer(self.clone()))
    }

    // initManager will start async saving the cache.
    pub(crate) fn init_manager(self: &Arc<Self>) {
        self.spawn_saver(&GLOBAL_CONTEXT);
    }

    fn spawn_saver(self: &Arc<Self>, shutdown: &Ctx) -> tokio::task::JoinHandle<()> {
        let manager = self.clone();
        let token = shutdown.to_token();
        let shutdown = shutdown.clone();
        spawn_supervised("metacache manager", token, move || {
            let manager = manager.clone();
            let shutdown = shutdown.clone();
            async move { manager.run_saver(&shutdown).await }
        })
    }

    // runSaver cleans up the caches and the trash once a minute, until the global context ends.
    async fn run_saver(&self, shutdown: &Ctx) {
        if !self.wait_for_object_layer(shutdown).await {
            return;
        }

        let first = tokio::time::Instant::now() + Duration::from_mins(1);
        let mut ticker = tokio::time::interval_at(first, Duration::from_mins(1));

        loop {
            let stopping = tokio::select! {
                _ = ticker.tick() => false,
                _ = shutdown.cancelled() => true,
            };
            if !stopping {
                self.cleanup_buckets().await;
            }
            self.purge_trash().await;
            if stopping {
                return;
            }
        }
    }

    // waitForObjectLayer waits until the object layer is ready.
    async fn wait_for_object_layer(&self, shutdown: &Ctx) -> bool {
        while !self.host.object_layer_ready() {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = shutdown.cancelled() => return false,
            }
        }
        true
    }

    // cleanupBuckets removes redundant and outdated caches of all buckets.
    async fn cleanup_buckets(&self) {
        let bucket_caches: Vec<Arc<BucketMetacache>> = self.mu.read().await.buckets.values().filter_map(|slot| slot.get().cloned()).collect();
        for bucket_cache in bucket_caches {
            bucket_cache.cleanup().await;
        }
    }

    // purgeTrash deletes the recently deleted lists that were not updated for too long.
    async fn purge_trash(&self) {
        let mut guard = self.mu.write().await;
        let expired: Vec<(String, Metacache)> = guard
            .trash
            .iter()
            .filter(|(_, trashed)| trashed.last_update.elapsed() > METACACHE_MAX_RUNNING_AGE)
            .map(|(key, trashed)| (key.clone(), trashed.clone()))
            .collect();
        for (key, trashed) in expired {
            trashed.delete(&Ctx::background(), &*self.host).await;
            guard.trash.remove(&key);
        }
    }

    // updateCacheEntry will update non-transient state.
    pub async fn update_cache_entry(self: &Arc<Self>, update: Metacache) -> Result<Metacache> {
        let guard = self.mu.read().await;
        if let Some(metadata) = guard.trash.get(&update.id) {
            return Ok(metadata.clone());
        }

        let cache = guard.buckets.get(&update.bucket).and_then(|slot| slot.get().cloned());
        drop(guard);
        if let Some(cache) = cache {
            return cache.update_cache_entry(update);
        }

        // We should have either a trashed bucket or this
        Err(anyhow::Error::new(StorageError::VolumeNotFound))
    }

    // getBucket will get a bucket metacache or load it from disk if needed.
    pub async fn get_bucket(self: &Arc<Self>, _ctx: &Ctx, bucket: &str) -> Arc<BucketMetacache> {
        self.init.call_once(|| self.init_manager());

        let slot = self.bucket_slot(bucket).await;
        // The first caller creates the index (and wipes the old blocks of the bucket), the others wait for it.
        slot.get_or_init(|| async { Arc::new(new_bucket_metacache(bucket, true, self.host.clone()).await) }).await.clone()
    }

    // bucketSlot is the slot of the bucket's index, added when the bucket is not known yet.
    async fn bucket_slot(&self, bucket: &str) -> Arc<tokio::sync::OnceCell<Arc<BucketMetacache>>> {
        if let Some(slot) = self.mu.read().await.buckets.get(bucket) {
            return slot.clone();
        }
        self.mu.write().await.buckets.entry(bucket.to_string()).or_default().clone()
    }

    // deleteBucketCache will delete the bucket cache if it exists.
    pub async fn delete_bucket_cache(self: &Arc<Self>, bucket: &str) {
        self.init.call_once(|| self.init_manager());
        let mut guard = self.mu.write().await;
        let Some(cache) = guard.buckets.remove(bucket).and_then(|slot| slot.get().cloned()) else {
            return;
        };
        drop(guard);

        // Since deletes may take some time we try to do it without
        // holding lock to m all the time.
        // TODO(port): Go holds b.mu across this loop; the guard cannot be held across await here.
        let caches = cache.clone_caches();
        for (key, mut cache) in caches {
            if cache.last_update.elapsed() > METACACHE_MAX_RUNNING_AGE {
                cache.delete(&Ctx::background(), &*self.host).await;
                continue;
            }
            cache.error = "Bucket deleted".to_string();
            cache.status = SCAN_STATE_ERROR;
            let mut guard = self.mu.write().await;
            guard.trash.insert(key, cache);
        }
    }

    // deleteAll will delete all caches.
    pub async fn delete_all(self: &Arc<Self>) {
        self.init.call_once(|| self.init_manager());
        let mut guard = self.mu.write().await;
        let bucket_caches: Vec<Arc<BucketMetacache>> = guard.buckets.drain().filter_map(|(_, slot)| slot.get().cloned()).collect();
        for cache in bucket_caches {
            cache.delete_all().await;
        }
    }
}

impl ListPathOptions {
    // checkMetacacheState should be used if data is not updating.
    // Should only be called if a failure occurred.
    // Ok(true): the scan of the cache has finished (all of its blocks have been written), Ok(false): it is still running,
    // or ended with an error that carries no message. (Go returns only the error; the flag is new.)
    // rpc is the peer that owns the cache: a remote node, or the local manager (Go: nil *peerRESTClient receiver).
    pub async fn check_metacache_state(&self, ctx: &Ctx, rpc: &MetacachePeerRef) -> Result<bool> {
        // We operate on a copy...
        let mut options = self.clone();
        options.create = false;
        let mut cache = rpc.get_metacache_listing(ctx, options).await?;

        if cache.status == SCAN_STATE_NONE || cache.file_not_found {
            return Err(anyhow::Error::new(StorageError::FileNotFound));
        }
        if cache.status == SCAN_STATE_SUCCESS || cache.status == SCAN_STATE_STARTED {
            if cache.last_update.elapsed() > METACACHE_MAX_RUNNING_AGE {
                // We got a stale entry, mark error on handling server.
                let err = anyhow!("timeout: list {} not updated", cache.id);
                cache.error = err.to_string();
                cache.status = SCAN_STATE_ERROR;
                let _ = rpc.update_metacache_listing(ctx, cache).await;
                return Err(err);
            }
            return Ok(cache.status == SCAN_STATE_SUCCESS);
        }
        if cache.error != "" {
            return Err(anyhow!("async cache listing failed with: {}", cache.error));
        }
        Ok(false)
    }
}

// LocalMetacachePeer answers the peer calls of a listing from the manager of this node.
pub(crate) struct LocalMetacachePeer(pub Arc<MetacacheManager>);

#[async_trait::async_trait]
impl MetacachePeer for LocalMetacachePeer {
    async fn update_metacache_listing(&self, _ctx: &Ctx, cache: Metacache) -> Result<Metacache> {
        self.0.update_cache_entry(cache).await
    }

    async fn get_metacache_listing(&self, ctx: &Ctx, options: ListPathOptions) -> Result<Metacache> {
        Ok(self.0.get_bucket(ctx, &options.bucket).await.find_cache(options))
    }
}
