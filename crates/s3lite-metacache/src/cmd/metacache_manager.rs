//! PORT OF go-src/cmd/metacache-manager.go (210 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use super::metacache::Metacache;
use crate::peer::MetacachePeer;
use tokio::sync::RwLock;

// TODO(port): Go keeps buckets/trash as fields guarded by mu; here mu owns them.
pub(crate) struct MetacacheManagerInner {
    pub buckets: HashMap<String, Arc<BucketMetacache>>,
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
        // Add a transient bucket.
        // Start saver when object layer is ready.
        let manager = self.clone();
        spawn_supervised("metacache manager", GLOBAL_CONTEXT.to_token(), move || {
            let manager = manager.clone();
            async move { manager.run_saver().await }
        });
    }

    // runSaver cleans up the caches and the trash once a minute, until the global context ends.
    async fn run_saver(&self) {
        self.wait_for_object_layer().await;

        let first = tokio::time::Instant::now() + Duration::from_mins(1);
        let mut ticker = tokio::time::interval_at(first, Duration::from_mins(1));

        let mut exit = false;
        while !exit {
            tokio::select! {
                _ = ticker.tick() => {}
                _ = GLOBAL_CONTEXT.cancelled() => {
                    exit = true;
                }
            }
            if !exit {
                self.cleanup_buckets().await;
            }
            self.purge_trash().await;
        }
    }

    // waitForObjectLayer waits until the object layer is ready.
    async fn wait_for_object_layer(&self) {
        while !self.host.object_layer_ready() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    // cleanupBuckets removes redundant and outdated caches of all buckets.
    async fn cleanup_buckets(&self) {
        let guard = self.mu.read().await;
        for (_, bucket_cache) in guard.buckets.iter() {
            bucket_cache.cleanup().await;
        }
    }

    // purgeTrash deletes the recently deleted lists that were not updated for too long.
    async fn purge_trash(&self) {
        let mut guard = self.mu.write().await;
        let keys: Vec<String> = guard.trash.keys().cloned().collect();
        for k in keys {
            let trashed = guard.trash.get(&k).unwrap().clone();
            if trashed.last_update.elapsed() > METACACHE_MAX_RUNNING_AGE {
                trashed.delete(&Ctx::background(), &*self.host).await;
                guard.trash.remove(&k);
            }
        }
    }

    // updateCacheEntry will update non-transient state.
    pub async fn update_cache_entry(self: &Arc<Self>, update: Metacache) -> Result<Metacache> {
        let guard = self.mu.read().await;
        if let Some(metadata) = guard.trash.get(&update.id) {
            return Ok(metadata.clone());
        }

        let cache = guard.buckets.get(&update.bucket).cloned();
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

        // Return a transient bucket for invalid or system buckets.
        let guard = self.mu.read().await;
        let cache = guard.buckets.get(bucket).cloned();
        if let Some(cache) = cache {
            drop(guard);
            if cache.bucket != bucket {
                logger::info("getBucket: cached bucket %s does not match this bucket %s", &[&cache.bucket, &bucket]);
                eprintln!("{}", std::backtrace::Backtrace::force_capture());
            }
            return cache;
        }

        drop(guard);
        let mut guard = self.mu.write().await;
        // See if someone else fetched it while we waited for the lock.
        let cache = guard.buckets.get(bucket).cloned();
        if let Some(cache) = cache {
            if cache.bucket != bucket {
                logger::info("getBucket: newly cached bucket %s does not match this bucket %s", &[&cache.bucket, &bucket]);
                eprintln!("{}", std::backtrace::Backtrace::force_capture());
            }
            return cache;
        }

        // New bucket. If we fail return the transient bucket.
        let cache = Arc::new(new_bucket_metacache(bucket, true, self.host.clone()).await);
        guard.buckets.insert(bucket.to_string(), cache.clone());
        cache
    }

    // deleteBucketCache will delete the bucket cache if it exists.
    pub async fn delete_bucket_cache(self: &Arc<Self>, bucket: &str) {
        self.init.call_once(|| self.init_manager());
        let mut guard = self.mu.write().await;
        let Some(cache) = guard.buckets.remove(bucket) else {
            return;
        };
        drop(guard);

        // Since deletes may take some time we try to do it without
        // holding lock to m all the time.
        // TODO(port): Go holds b.mu across this loop; the guard cannot be held across await here.
        let (caches, _) = cache.clone_caches();
        let keys: Vec<String> = caches.keys().cloned().collect();
        for k in keys {
            let mut cache = caches.get(&k).unwrap().clone();
            if cache.last_update.elapsed() > METACACHE_MAX_RUNNING_AGE {
                cache.delete(&Ctx::background(), &*self.host).await;
                continue;
            }
            cache.error = "Bucket deleted".to_string();
            cache.status = SCAN_STATE_ERROR;
            let mut guard = self.mu.write().await;
            guard.trash.insert(k, cache);
        }
    }

    // deleteAll will delete all caches.
    pub async fn delete_all(self: &Arc<Self>) {
        self.init.call_once(|| self.init_manager());
        let mut guard = self.mu.write().await;
        let buckets: Vec<String> = guard.buckets.keys().cloned().collect();
        for bucket in buckets {
            let cache = guard.buckets.get(&bucket).unwrap().clone();
            cache.delete_all().await;
            guard.buckets.remove(&bucket);
        }
    }
}

impl ListPathOptions {
    // checkMetacacheState should be used if data is not updating.
    // Should only be called if a failure occurred.
    // rpc is the peer that owns the cache: a remote node, or the local manager (Go: nil *peerRESTClient receiver).
    pub async fn check_metacache_state(&self, ctx: &Ctx, rpc: &MetacachePeerRef) -> Result<()> {
        // We operate on a copy...
        let mut options = self.clone();
        options.create = false;
        let cache = rpc.get_metacache_listing(ctx, options).await?;
        let mut cache = cache.clone();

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
            return Ok(());
        }
        if cache.error != "" {
            return Err(anyhow!("async cache listing failed with: {}", cache.error));
        }
        Ok(())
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
