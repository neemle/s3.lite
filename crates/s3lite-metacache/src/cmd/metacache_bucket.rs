//! PORT OF go-src/cmd/metacache-bucket.go (258 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use parking_lot::RwLock as PLRwLock;

use crate::internal::logger;
use crate::pkg::console;
use s3lite_ctx::Ctx;
use super::metacache::Metacache;

// a bucketMetacache keeps track of all caches generated
// for a bucket.
// NOTE: Go guards caches/cachesRoot/updated with `mu`; here `mu` owns that state, so the shared
// `Arc<bucketMetacache>` is used through `&self` methods. The lock is never held across an `.await`.
pub struct BucketMetacache {
    // Name of bucket
    pub bucket: String,

    // What the cache reads from the server (debug switch, whole-prefix delete).
    pub host: Arc<dyn MetacacheHost>,

    // Internal state
    pub mu: PLRwLock<BucketMetacacheState>, // `msg:"-"`
}

#[derive(Default)]
pub struct BucketMetacacheState {
    // caches indexed by id.
    pub caches: HashMap<String, Metacache>,
    // cache ids indexed by root paths
    pub caches_root: HashMap<String, Vec<String>>, // `msg:"-"`

    pub updated: bool, // `msg:"-"`
}

#[async_trait::async_trait]
pub trait DeleteAllStorager: Send + Sync {
    async fn delete_all(&self, bucket: &str, prefix: &str);
}

// newBucketMetacache creates a new bucketMetacache.
// Optionally remove all existing caches.
pub async fn new_bucket_metacache(bucket: &str, cleanup: bool, host: Arc<dyn MetacacheHost>) -> BucketMetacache {
    if cleanup {
        // Recursively delete all caches.
        // Go: if the object layer is a deleteAllStorager, delete everything below the bucket's cache prefix.
        if host.delete_all_support() == DeleteAllSupport::Supported {
            let ctx = Ctx::background();
            host.delete_all(&ctx, host.sys_dirs().meta(), &metacache_prefix_for_id(bucket, SLASH_PATH_SEPARATOR)).await;
        }
    }
    BucketMetacache {
        bucket: bucket.to_string(),
        host,
        mu: PLRwLock::new(BucketMetacacheState {
            caches: HashMap::with_capacity(10),
            caches_root: HashMap::with_capacity(10),
            updated: false,
        }),
    }
}

impl BucketMetacache {
    pub fn debugf(&self, format: String) {
        if self.host.debug_log() {
            console::debugf(&format!("{format}\n"));
        }
    }

    // findCache will attempt to find a matching cache for the provided options.
    // If a cache with the same ID exists already it will be returned.
    // If none can be found a new is created with the provided ID.
    // NOTE: the Go `if b == nil` branch (logger.Info("bucketMetacache.findCache: nil cache for bucket %s", o.Bucket); return metacache{})
    // cannot occur with a Rust receiver.
    pub fn find_cache(&self, o: ListPathOptions) -> Metacache {
        if o.bucket != self.bucket {
            logger::info("bucketMetacache.findCache: bucket %s does not match this bucket %s", &[&o.bucket, &self.bucket]);
            eprintln!("{}", std::backtrace::Backtrace::force_capture()); // debug.PrintStack()
            return Metacache::default();
        }

        // Grab a write lock, since we create one if we cannot find one.
        let mut g = self.mu.write();
        let state = &mut *g;

        // Check if exists already.
        if let Some(c) = state.caches.get(&o.id) {
            let mut c = c.clone();
            c.last_handout = Timestamp::now();
            state.caches.insert(o.id.clone(), c.clone());
            self.debugf(format!("returning existing {:?}", o.id));
            return c;
        }

        if !o.create {
            return Metacache {
                id: o.id.clone(),
                bucket: o.bucket,
                status: SCAN_STATE_NONE,
                ..Default::default()
            };
        }

        // Create new and add.
        let best = o.new_metacache();
        state.caches.insert(o.id, best.clone());
        state.caches_root.entry(best.root.clone()).or_default().push(best.id.clone());
        state.updated = true;
        self.debugf(format!("returning new cache {}, bucket: {:?}", best.id, best.bucket));
        best
    }

    // cleanup removes redundant and outdated entries.
    pub async fn cleanup(&self) {
        // Test on a copy
        // cleanup is the only one deleting caches.
        let (caches, _) = self.clone_caches();

        // Entries to remove.
        let stale = caches.iter().filter(|(id, cache)| self.is_stale(id, cache));
        let mut remove: HashSet<String> = stale.map(|(id, _)| id.clone()).collect();

        // If above limit, remove the caches with the oldest handout time.
        remove_overflowing_caches(&caches, &mut remove);

        for id in remove.iter() {
            self.delete_cache(id).await;
        }
    }

    // isStale reports whether the cache stored under `id` is outdated or does not belong here.
    fn is_stale(&self, id: &String, cache: &Metacache) -> bool {
        if !cache.worth_keeping() {
            self.debugf(format!("cache {id} not worth keeping"));
            return true;
        }
        if &cache.id != id {
            logger::info("cache ID mismatch %s != %s", &[id, &cache.id]);
            return true;
        }
        if cache.bucket != self.bucket {
            logger::info("cache bucket mismatch %s != %s", &[&self.bucket, &cache.bucket]);
            return true;
        }
        false
    }

    // updateCacheEntry will update a cache.
    // Returns the updated status.
    pub fn update_cache_entry(&self, update: Metacache) -> Result<Metacache> {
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
    pub fn clone_caches(&self) -> (HashMap<String, Metacache>, HashMap<String, Vec<String>>) {
        let g = self.mu.read();
        let mut destination: HashMap<String, Metacache> = HashMap::with_capacity(g.caches.len());
        for (k, v) in g.caches.iter() {
            destination.insert(k.clone(), v.clone());
        }
        // Copy indexes
        let mut dst2: HashMap<String, Vec<String>> = HashMap::with_capacity(g.caches_root.len());
        for (k, v) in g.caches_root.iter() {
            let temporary = v.clone();
            dst2.insert(k.clone(), temporary);
        }

        (destination, dst2)
    }

    // deleteAll will delete all on disk data for ALL caches.
    // Deletes are performed concurrently.
    pub async fn delete_all(&self) {
        let ctx = Ctx::background();

        match self.host.delete_all_support() {
            DeleteAllSupport::NoObjectLayer => return,
            DeleteAllSupport::Unsupported => {
                bug_log_if(&ctx, Some(&anyhow!("bucketMetacache: expected objAPI to be 'deleteAllStorager'")), &[]);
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
            g.caches_root = HashMap::with_capacity(10);
        }
        // Delete all.
        self.host.delete_all(&ctx, self.host.sys_dirs().meta(), &metacache_prefix_for_id(&self.bucket, SLASH_PATH_SEPARATOR)).await;
    }

    // deleteCache will delete a specific cache and all files related to it across the cluster.
    pub async fn delete_cache(&self, id: &str) {
        let c = self.unregister_cache(id);
        if let Some(c) = c {
            c.delete(&Ctx::background(), &*self.host).await;
        }
    }

    // unregisterCache removes the cache from the index and returns it.
    fn unregister_cache(&self, id: &str) -> Option<Metacache> {
        let mut g = self.mu.write();
        let c = g.caches.get(id).cloned()?;
        // Delete from root map.
        let mut list = g.caches_root.get(&c.root).cloned().unwrap_or_default();
        if let Some(pos) = list.iter().position(|cached| cached.as_str() == id) {
            list.remove(pos);
        }
        g.caches_root.insert(c.root.clone(), list);
        g.caches.remove(id);
        g.updated = true;
        Some(c)
    }
}

// removeOverflowingCaches adds the caches that are above the limit and were not handed out for too long to `remove`.
fn remove_overflowing_caches(caches: &HashMap<String, Metacache>, remove: &mut HashSet<String>) {
    if (caches.len() - remove.len()) as i64 <= METACACHE_MAX_ENTRIES as i64 {
        return;
    }
    let mut remain_caches: Vec<&Metacache> = Vec::with_capacity(caches.len() - remove.len());
    remain_caches.extend(caches.iter().filter(|(id, _)| !remove.contains(*id)).map(|(_, cache)| cache));
    if remain_caches.len() as i64 <= METACACHE_MAX_ENTRIES as i64 {
        return;
    }
    // Sort oldest last...
    remain_caches.sort_by_key(|a| a.last_handout);
    // Keep first metacacheMaxEntries...
    for cache in remain_caches[METACACHE_MAX_ENTRIES as usize..].iter() {
        // time.Since(cache.lastHandout) > metacacheMaxClientWait
        if (Timestamp::now() - cache.last_handout).to_std().unwrap_or_default() > METACACHE_MAX_CLIENT_WAIT {
            remove.insert(cache.id.clone());
        }
    }
}
