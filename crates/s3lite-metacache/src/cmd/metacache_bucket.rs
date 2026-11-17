//! PORT OF go-src/cmd/metacache-bucket.go (258 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use chrono::{DateTime, Utc};
use parking_lot::RwLock as PLRwLock;

use crate::internal::logger;
use crate::pkg::console;
use s3lite_ctx::Ctx;
use super::metacache::metacache;

// a bucketMetacache keeps track of all caches generated
// for a bucket.
// NOTE: Go guards caches/cachesRoot/updated with `mu`; here `mu` owns that state, so the shared
// `Arc<bucketMetacache>` is used through `&self` methods. The lock is never held across an `.await`.
pub struct bucketMetacache {
    // Name of bucket
    pub bucket: String,

    // What the cache reads from the server (debug switch, whole-prefix delete).
    pub host: Arc<dyn MetacacheHost>,

    // Internal state
    pub mu: PLRwLock<bucketMetacacheState>, // `msg:"-"`
}

#[derive(Default)]
pub struct bucketMetacacheState {
    // caches indexed by id.
    pub caches: HashMap<String, metacache>,
    // cache ids indexed by root paths
    pub cachesRoot: HashMap<String, Vec<String>>, // `msg:"-"`

    pub updated: bool, // `msg:"-"`
}

#[async_trait::async_trait]
pub trait deleteAllStorager: Send + Sync {
    async fn deleteAll(&self, bucket: &str, prefix: &str);
}

// newBucketMetacache creates a new bucketMetacache.
// Optionally remove all existing caches.
pub async fn newBucketMetacache(bucket: &str, cleanup: bool, host: Arc<dyn MetacacheHost>) -> bucketMetacache {
    if cleanup {
        // Recursively delete all caches.
        // Go: if the object layer is a deleteAllStorager, delete everything below the bucket's cache prefix.
        if host.delete_all_support() == DeleteAllSupport::Supported {
            let ctx = Ctx::background();
            host.delete_all(&ctx, host.sys_dirs().meta(), &metacachePrefixForID(bucket, slashSeparator)).await;
        }
    }
    bucketMetacache {
        bucket: bucket.to_string(),
        host,
        mu: PLRwLock::new(bucketMetacacheState {
            caches: HashMap::with_capacity(10),
            cachesRoot: HashMap::with_capacity(10),
            updated: false,
        }),
    }
}

impl bucketMetacache {
    pub fn debugf(&self, format: String) {
        if self.host.debug_log() {
            console::Debugf(&format!("{format}\n"));
        }
    }

    // findCache will attempt to find a matching cache for the provided options.
    // If a cache with the same ID exists already it will be returned.
    // If none can be found a new is created with the provided ID.
    // NOTE: the Go `if b == nil` branch (logger.Info("bucketMetacache.findCache: nil cache for bucket %s", o.Bucket); return metacache{})
    // cannot occur with a Rust receiver.
    pub fn findCache(&self, o: listPathOptions) -> metacache {
        if o.Bucket != self.bucket {
            logger::Info("bucketMetacache.findCache: bucket %s does not match this bucket %s", &[&o.Bucket, &self.bucket]);
            eprintln!("{}", std::backtrace::Backtrace::force_capture()); // debug.PrintStack()
            return metacache::default();
        }

        // Grab a write lock, since we create one if we cannot find one.
        let mut g = self.mu.write();
        let st = &mut *g;

        // Check if exists already.
        if let Some(c) = st.caches.get(&o.ID) {
            let mut c = c.clone();
            c.lastHandout = Timestamp::now();
            st.caches.insert(o.ID.clone(), c.clone());
            self.debugf(format!("returning existing {:?}", o.ID));
            return c;
        }

        if !o.Create {
            return metacache {
                id: o.ID.clone(),
                bucket: o.Bucket,
                status: scanStateNone,
                ..Default::default()
            };
        }

        // Create new and add.
        let best = o.newMetacache();
        st.caches.insert(o.ID, best.clone());
        st.cachesRoot.entry(best.root.clone()).or_default().push(best.id.clone());
        st.updated = true;
        self.debugf(format!("returning new cache {}, bucket: {:?}", best.id, best.bucket));
        best
    }

    // cleanup removes redundant and outdated entries.
    pub async fn cleanup(&self) {
        // Test on a copy
        // cleanup is the only one deleting caches.
        let (caches, _) = self.cloneCaches();

        // Entries to remove.
        let stale = caches.iter().filter(|(id, cache)| self.isStale(id, cache));
        let mut remove: HashSet<String> = stale.map(|(id, _)| id.clone()).collect();

        // If above limit, remove the caches with the oldest handout time.
        removeOverflowingCaches(&caches, &mut remove);

        for id in remove.iter() {
            self.deleteCache(id).await;
        }
    }

    // isStale reports whether the cache stored under `id` is outdated or does not belong here.
    fn isStale(&self, id: &String, cache: &metacache) -> bool {
        if !cache.worthKeeping() {
            self.debugf(format!("cache {id} not worth keeping"));
            return true;
        }
        if &cache.id != id {
            logger::Info("cache ID mismatch %s != %s", &[id, &cache.id]);
            return true;
        }
        if cache.bucket != self.bucket {
            logger::Info("cache bucket mismatch %s != %s", &[&self.bucket, &cache.bucket]);
            return true;
        }
        false
    }

    // updateCacheEntry will update a cache.
    // Returns the updated status.
    pub fn updateCacheEntry(&self, update: metacache) -> Result<metacache> {
        let mut g = self.mu.write();
        let mut existing = match g.caches.get(&update.id) {
            Some(existing) => existing.clone(),
            None => return Err(StorageError::FileNotFound.into()),
        };
        existing.update(update.clone());
        g.caches.insert(update.id, existing.clone());
        g.updated = true;
        Ok(existing)
    }

    // cloneCaches will return a clone of all current caches.
    pub fn cloneCaches(&self) -> (HashMap<String, metacache>, HashMap<String, Vec<String>>) {
        let g = self.mu.read();
        let mut dst: HashMap<String, metacache> = HashMap::with_capacity(g.caches.len());
        for (k, v) in g.caches.iter() {
            dst.insert(k.clone(), v.clone());
        }
        // Copy indexes
        let mut dst2: HashMap<String, Vec<String>> = HashMap::with_capacity(g.cachesRoot.len());
        for (k, v) in g.cachesRoot.iter() {
            let tmp = v.clone();
            dst2.insert(k.clone(), tmp);
        }

        (dst, dst2)
    }

    // deleteAll will delete all on disk data for ALL caches.
    // Deletes are performed concurrently.
    pub async fn deleteAll(&self) {
        let ctx = Ctx::background();

        match self.host.delete_all_support() {
            DeleteAllSupport::NoObjectLayer => return,
            DeleteAllSupport::Unsupported => {
                bugLogIf(&ctx, Some(&anyhow!("bucketMetacache: expected objAPI to be 'deleteAllStorager'")), &[]);
                return;
            }
            DeleteAllSupport::Supported => {}
        }

        // Go holds mu across the whole delete; a std lock cannot be held across `.await`, so the (now empty)
        // index is installed first and the data of the old caches is deleted afterwards.
        {
            let mut g = self.mu.write();
            g.updated = true;
            g.caches = HashMap::with_capacity(10);
            g.cachesRoot = HashMap::with_capacity(10);
        }
        // Delete all.
        self.host.delete_all(&ctx, self.host.sys_dirs().meta(), &metacachePrefixForID(&self.bucket, slashSeparator)).await;
    }

    // deleteCache will delete a specific cache and all files related to it across the cluster.
    pub async fn deleteCache(&self, id: &str) {
        let c = self.unregisterCache(id);
        if let Some(c) = c {
            c.delete(&Ctx::background(), &*self.host).await;
        }
    }

    // unregisterCache removes the cache from the index and returns it.
    fn unregisterCache(&self, id: &str) -> Option<metacache> {
        let mut g = self.mu.write();
        let c = g.caches.get(id).cloned()?;
        // Delete from root map.
        let mut list = g.cachesRoot.get(&c.root).cloned().unwrap_or_default();
        if let Some(pos) = list.iter().position(|cached| cached.as_str() == id) {
            list.remove(pos);
        }
        g.cachesRoot.insert(c.root.clone(), list);
        g.caches.remove(id);
        g.updated = true;
        Some(c)
    }
}

// removeOverflowingCaches adds the caches that are above the limit and were not handed out for too long to `remove`.
fn removeOverflowingCaches(caches: &HashMap<String, metacache>, remove: &mut HashSet<String>) {
    if (caches.len() - remove.len()) as i64 <= metacacheMaxEntries as i64 {
        return;
    }
    let mut remainCaches: Vec<&metacache> = Vec::with_capacity(caches.len() - remove.len());
    remainCaches.extend(caches.iter().filter(|(id, _)| !remove.contains(*id)).map(|(_, cache)| cache));
    if remainCaches.len() as i64 <= metacacheMaxEntries as i64 {
        return;
    }
    // Sort oldest last...
    remainCaches.sort_by_key(|a| a.lastHandout);
    // Keep first metacacheMaxEntries...
    for cache in remainCaches[metacacheMaxEntries as usize..].iter() {
        // time.Since(cache.lastHandout) > metacacheMaxClientWait
        if (Timestamp::now() - cache.lastHandout).to_std().unwrap_or_default() > metacacheMaxClientWait {
            remove.insert(cache.id.clone());
        }
    }
}
