//! PORT OF go-src/cmd/metacache-manager.go (210 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;
use crate::vendor::context::{self, Context};
use crate::internal::logger;
use crate::vendor::time;
use super::metacache::metacache;
use once_cell::sync::Lazy;
use tokio::sync::RwLock;

// localMetacacheMgr is the *local* manager for this peer.
// It should never be used directly since buckets are
// distributed deterministically.
// Therefore no cluster locks are required.
pub static localMetacacheMgr: Lazy<Arc<metacacheManager>> = Lazy::new(|| {
    Arc::new(metacacheManager {
        mu: RwLock::new(metacacheManagerInner {
            buckets: HashMap::new(),
            trash: HashMap::new(),
        }),
        init: std::sync::Once::new(),
    })
});

// TODO(port): Go keeps buckets/trash as fields guarded by mu; here mu owns them.
pub struct metacacheManagerInner {
    pub buckets: HashMap<String, Arc<bucketMetacache>>,
    pub trash: HashMap<String, metacache>, // Recently deleted lists.
}

pub struct metacacheManager {
    pub mu: RwLock<metacacheManagerInner>,
    pub init: std::sync::Once,
}

pub const metacacheMaxEntries: usize = 5000;

impl metacacheManager {
    // initManager will start async saving the cache.
    pub fn initManager(self: &Arc<Self>) {
        // Add a transient bucket.
        // Start saver when object layer is ready.
        let m = self.clone();
        spawn_supervised("metacache manager", GlobalContext.token.clone(), move || {
            let m = m.clone();
            async move {
                let mut objAPI = newObjectLayerFn();
                while objAPI.is_none() {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    objAPI = newObjectLayerFn();
                }

                let first = tokio::time::Instant::now() + Duration::from_secs(60);
                let mut t = tokio::time::interval_at(first, Duration::from_secs(60));

                let mut exit = false;
                while !exit {
                    tokio::select! {
                        _ = t.tick() => {}
                        _ = GlobalContext.Done() => {
                            exit = true;
                        }
                    }
                    {
                        let g = m.mu.read().await;
                        for (_, v) in g.buckets.iter() {
                            if !exit {
                                v.cleanup().await;
                            }
                        }
                    }
                    {
                        let mut g = m.mu.write().await;
                        let keys: Vec<String> = g.trash.keys().cloned().collect();
                        for k in keys {
                            let v = g.trash.get(&k).unwrap().clone();
                            if time::Since(v.lastUpdate) > metacacheMaxRunningAge {
                                v.delete(&context::Background()).await;
                                g.trash.remove(&k);
                            }
                        }
                    }
                }
            }
        });
    }

    // updateCacheEntry will update non-transient state.
    pub async fn updateCacheEntry(self: &Arc<Self>, update: metacache) -> Result<metacache> {
        let g = self.mu.read().await;
        if let Some(meta) = g.trash.get(&update.id) {
            return Ok(meta.clone());
        }

        let b = g.buckets.get(&update.bucket).cloned();
        drop(g);
        if let Some(b) = b {
            return b.updateCacheEntry(update);
        }

        // We should have either a trashed bucket or this
        Err(anyhow::Error::new(StorageError::VolumeNotFound))
    }

    // getBucket will get a bucket metacache or load it from disk if needed.
    pub async fn getBucket(self: &Arc<Self>, ctx: &Context, bucket: &str) -> Arc<bucketMetacache> {
        self.init.call_once(|| self.initManager());

        // Return a transient bucket for invalid or system buckets.
        let g = self.mu.read().await;
        let b = g.buckets.get(bucket).cloned();
        if let Some(b) = b {
            drop(g);
            if b.bucket != bucket {
                logger::Info("getBucket: cached bucket %s does not match this bucket %s", &[&b.bucket, &bucket]);
                eprintln!("{}", std::backtrace::Backtrace::force_capture());
            }
            return b;
        }

        drop(g);
        let mut g = self.mu.write().await;
        // See if someone else fetched it while we waited for the lock.
        let b = g.buckets.get(bucket).cloned();
        if let Some(b) = b {
            if b.bucket != bucket {
                logger::Info("getBucket: newly cached bucket %s does not match this bucket %s", &[&b.bucket, &bucket]);
                eprintln!("{}", std::backtrace::Backtrace::force_capture());
            }
            return b;
        }

        // New bucket. If we fail return the transient bucket.
        let b = Arc::new(newBucketMetacache(bucket, true).await);
        g.buckets.insert(bucket.to_string(), b.clone());
        b
    }

    // deleteBucketCache will delete the bucket cache if it exists.
    pub async fn deleteBucketCache(self: &Arc<Self>, bucket: &str) {
        self.init.call_once(|| self.initManager());
        let mut g = self.mu.write().await;
        let b = match g.buckets.remove(bucket) {
            Some(b) => b,
            None => {
                return;
            }
        };
        drop(g);

        // Since deletes may take some time we try to do it without
        // holding lock to m all the time.
        // TODO(port): Go holds b.mu across this loop; the guard cannot be held across await here.
        let (caches, _) = b.cloneCaches();
        let keys: Vec<String> = caches.keys().cloned().collect();
        for k in keys {
            let mut v = caches.get(&k).unwrap().clone();
            if time::Since(v.lastUpdate) > metacacheMaxRunningAge {
                v.delete(&context::Background()).await;
                continue;
            }
            v.error = "Bucket deleted".to_string();
            v.status = scanStateError;
            let mut g = self.mu.write().await;
            g.trash.insert(k, v);
        }
    }

    // deleteAll will delete all caches.
    pub async fn deleteAll(self: &Arc<Self>) {
        self.init.call_once(|| self.initManager());
        let mut g = self.mu.write().await;
        let buckets: Vec<String> = g.buckets.keys().cloned().collect();
        for bucket in buckets {
            let b = g.buckets.get(&bucket).unwrap().clone();
            b.deleteAll().await;
            g.buckets.remove(&bucket);
        }
    }
}

impl listPathOptions {
    // checkMetacacheState should be used if data is not updating.
    // Should only be called if a failure occurred.
    // rpc is nil (None) for the local peer, in which case the local manager is used (Go: nil *peerRESTClient receiver).
    pub async fn checkMetacacheState(&self, ctx: &Context, rpc: &Option<Arc<peerRESTClient>>) -> Result<()> {
        // We operate on a copy...
        let mut o = self.clone();
        o.Create = false;
        let c = match rpc {
            Some(rpc) => peerRESTClient::GetMetacacheListing(Some(rpc.as_ref()), ctx, o).await?,
            None => (&localMetacacheMgr.getBucket(ctx, &o.Bucket).await).findCache(o),
        };
        let mut cache = c.clone();

        if cache.status == scanStateNone || cache.fileNotFound {
            return Err(anyhow::Error::new(StorageError::FileNotFound));
        }
        if cache.status == scanStateSuccess || cache.status == scanStateStarted {
            if time::Since(cache.lastUpdate) > metacacheMaxRunningAge {
                // We got a stale entry, mark error on handling server.
                let err = anyhow!("timeout: list {} not updated", cache.id);
                cache.error = err.to_string();
                cache.status = scanStateError;
                let _ = match rpc {
                    Some(rpc) => peerRESTClient::UpdateMetacacheListing(Some(rpc.as_ref()), ctx, cache).await,
                    None => localMetacacheMgr.updateCacheEntry(cache).await,
                };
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
