//! PORT OF go-src/cmd/metacache-manager.go (210 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use super::metacache::metacache;
use crate::peer::MetacachePeer;
use tokio::sync::RwLock;

// TODO(port): Go keeps buckets/trash as fields guarded by mu; here mu owns them.
pub(crate) struct metacacheManagerInner {
    pub buckets: HashMap<String, Arc<bucketMetacache>>,
    pub trash: HashMap<String, metacache>, // Recently deleted lists.
}

// metacacheManager is the *local* manager for this peer (one per object layer, built over its host).
// It should never be used directly since buckets are
// distributed deterministically.
// Therefore no cluster locks are required.
pub struct metacacheManager {
    pub(crate) mu: RwLock<metacacheManagerInner>,
    pub init: std::sync::Once,
    // What the caches read from the server (object layer readiness, debug switch, whole-prefix delete).
    pub host: Arc<dyn MetacacheHost>,
}

pub const metacacheMaxEntries: usize = 5000;

impl metacacheManager {
    // new builds an empty manager over `host`; the saver starts with the first use.
    pub fn new(host: Arc<dyn MetacacheHost>) -> Arc<Self> {
        Arc::new(metacacheManager {
            mu: RwLock::new(metacacheManagerInner {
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
    pub(crate) fn initManager(self: &Arc<Self>) {
        // Add a transient bucket.
        // Start saver when object layer is ready.
        let m = self.clone();
        spawn_supervised("metacache manager", GlobalContext.to_token(), move || {
            let m = m.clone();
            async move { m.runSaver().await }
        });
    }

    // runSaver cleans up the caches and the trash once a minute, until the global context ends.
    async fn runSaver(&self) {
        self.waitForObjectLayer().await;

        let first = tokio::time::Instant::now() + Duration::from_mins(1);
        let mut t = tokio::time::interval_at(first, Duration::from_mins(1));

        let mut exit = false;
        while !exit {
            tokio::select! {
                _ = t.tick() => {}
                _ = GlobalContext.cancelled() => {
                    exit = true;
                }
            }
            if !exit {
                self.cleanupBuckets().await;
            }
            self.purgeTrash().await;
        }
    }

    // waitForObjectLayer waits until the object layer is ready.
    async fn waitForObjectLayer(&self) {
        while !self.host.object_layer_ready() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    // cleanupBuckets removes redundant and outdated caches of all buckets.
    async fn cleanupBuckets(&self) {
        let g = self.mu.read().await;
        for (_, v) in g.buckets.iter() {
            v.cleanup().await;
        }
    }

    // purgeTrash deletes the recently deleted lists that were not updated for too long.
    async fn purgeTrash(&self) {
        let mut g = self.mu.write().await;
        let keys: Vec<String> = g.trash.keys().cloned().collect();
        for k in keys {
            let v = g.trash.get(&k).unwrap().clone();
            if v.lastUpdate.elapsed() > metacacheMaxRunningAge {
                v.delete(&Ctx::background(), &*self.host).await;
                g.trash.remove(&k);
            }
        }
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
    pub async fn getBucket(self: &Arc<Self>, _ctx: &Ctx, bucket: &str) -> Arc<bucketMetacache> {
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
        let b = Arc::new(newBucketMetacache(bucket, true, self.host.clone()).await);
        g.buckets.insert(bucket.to_string(), b.clone());
        b
    }

    // deleteBucketCache will delete the bucket cache if it exists.
    pub async fn deleteBucketCache(self: &Arc<Self>, bucket: &str) {
        self.init.call_once(|| self.initManager());
        let mut g = self.mu.write().await;
        let Some(b) = g.buckets.remove(bucket) else {
            return;
        };
        drop(g);

        // Since deletes may take some time we try to do it without
        // holding lock to m all the time.
        // TODO(port): Go holds b.mu across this loop; the guard cannot be held across await here.
        let (caches, _) = b.cloneCaches();
        let keys: Vec<String> = caches.keys().cloned().collect();
        for k in keys {
            let mut v = caches.get(&k).unwrap().clone();
            if v.lastUpdate.elapsed() > metacacheMaxRunningAge {
                v.delete(&Ctx::background(), &*self.host).await;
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
    // rpc is the peer that owns the cache: a remote node, or the local manager (Go: nil *peerRESTClient receiver).
    pub async fn checkMetacacheState(&self, ctx: &Ctx, rpc: &MetacachePeerRef) -> Result<()> {
        // We operate on a copy...
        let mut o = self.clone();
        o.Create = false;
        let c = rpc.GetMetacacheListing(ctx, o).await?;
        let mut cache = c.clone();

        if cache.status == scanStateNone || cache.fileNotFound {
            return Err(anyhow::Error::new(StorageError::FileNotFound));
        }
        if cache.status == scanStateSuccess || cache.status == scanStateStarted {
            if cache.lastUpdate.elapsed() > metacacheMaxRunningAge {
                // We got a stale entry, mark error on handling server.
                let err = anyhow!("timeout: list {} not updated", cache.id);
                cache.error = err.to_string();
                cache.status = scanStateError;
                let _ = rpc.UpdateMetacacheListing(ctx, cache).await;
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
pub(crate) struct LocalMetacachePeer(pub Arc<metacacheManager>);

#[async_trait::async_trait]
impl MetacachePeer for LocalMetacachePeer {
    async fn UpdateMetacacheListing(&self, _ctx: &Ctx, m: metacache) -> Result<metacache> {
        self.0.updateCacheEntry(m).await
    }

    async fn GetMetacacheListing(&self, ctx: &Ctx, o: listPathOptions) -> Result<metacache> {
        Ok(self.0.getBucket(ctx, &o.Bucket).await.findCache(o))
    }
}
