//! PORT OF go-src/cmd/metacache-bucket.go (258 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use chrono::{DateTime, Utc};
use parking_lot::RwLock as PLRwLock;

use crate::internal::logger;
use crate::pkg::console;
use crate::vendor::context::Context;
use super::metacache::metacache;

// a bucketMetacache keeps track of all caches generated
// for a bucket.
// NOTE: Go guards caches/cachesRoot/updated with `mu`; here `mu` owns that state, so the shared
// `Arc<bucketMetacache>` is used through `&self` methods. The lock is never held across an `.await`.
#[derive(Default)]
pub struct bucketMetacache {
    // Name of bucket
    pub bucket: String,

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
pub async fn newBucketMetacache(bucket: &str, cleanup: bool) -> bucketMetacache {
    if cleanup {
        // Recursively delete all caches.
        let objAPI = newObjectLayerFn();
        if let Some(objAPI) = objAPI {
            // TODO(port): Go type assertion objAPI.(deleteAllStorager); assumes ObjectLayer exposes as_deleteAllStorager()
            let ez = objAPI.as_any().downcast_ref::<erasureServerPools>();
            if let Some(ez) = ez {
                let ctx = Context::Background();
                ez.deleteAll(&ctx, minioMetaBucket, &metacachePrefixForID(bucket, slashSeparator)).await;
            }
        }
    }
    bucketMetacache {
        bucket: bucket.to_string(),
        mu: PLRwLock::new(bucketMetacacheState {
            caches: HashMap::with_capacity(10),
            cachesRoot: HashMap::with_capacity(10),
            updated: false,
        }),
    }
}

impl bucketMetacache {
    pub fn debugf(&self, format: String) {
        if *serverDebugLog {
            console::Debugf(&format!("{}\n", format));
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
            c.lastHandout = crate::domain::kernel::gotime::Now();
            st.caches.insert(o.ID.clone(), c.clone());
            self.debugf(format!("returning existing {:?}", o.ID));
            return c;
        }

        if !o.Create {
            return metacache {
                id: o.ID.clone(),
                bucket: o.Bucket.clone(),
                status: scanStateNone,
                ..Default::default()
            };
        }

        // Create new and add.
        let best = o.newMetacache();
        st.caches.insert(o.ID.clone(), best.clone());
        st.cachesRoot.entry(best.root.clone()).or_default().push(best.id.clone());
        st.updated = true;
        self.debugf(format!("returning new cache {}, bucket: {:?}", best.id, best.bucket));
        best
    }

    // cleanup removes redundant and outdated entries.
    pub async fn cleanup(&self) {
        // Entries to remove.
        let mut remove: HashSet<String> = HashSet::new();

        // Test on a copy
        // cleanup is the only one deleting caches.
        let (caches, _) = self.cloneCaches();

        for (id, cache) in caches.iter() {
            if !cache.worthKeeping() {
                self.debugf(format!("cache {} not worth keeping", id));
                remove.insert(id.clone());
                continue;
            }
            if &cache.id != id {
                logger::Info("cache ID mismatch %s != %s", &[id, &cache.id]);
                remove.insert(id.clone());
                continue;
            }
            if cache.bucket != self.bucket {
                logger::Info("cache bucket mismatch %s != %s", &[&self.bucket, &cache.bucket]);
                remove.insert(id.clone());
                continue;
            }
        }

        // If above limit, remove the caches with the oldest handout time.
        if (caches.len() - remove.len()) as i64 > metacacheMaxEntries as i64 {
            let mut remainCaches: Vec<metacache> = Vec::with_capacity(caches.len() - remove.len());
            for (id, cache) in caches.iter() {
                if remove.contains(id) {
                    continue;
                }
                remainCaches.push(cache.clone());
            }
            if remainCaches.len() as i64 > metacacheMaxEntries as i64 {
                // Sort oldest last...
                remainCaches.sort_by(|a, b| a.lastHandout.cmp(&b.lastHandout));
                // Keep first metacacheMaxEntries...
                for cache in remainCaches[metacacheMaxEntries as usize..].iter() {
                    // time.Since(cache.lastHandout) > metacacheMaxClientWait
                    if (crate::domain::kernel::gotime::Now() - cache.lastHandout).to_std().unwrap_or_default() > metacacheMaxClientWait {
                        remove.insert(cache.id.clone());
                    }
                }
            }
        }

        for id in remove.iter() {
            self.deleteCache(id).await;
        }
    }

    // updateCacheEntry will update a cache.
    // Returns the updated status.
    pub fn updateCacheEntry(&self, update: metacache) -> Result<metacache> {
        let mut g = self.mu.write();
        let mut existing = match g.caches.get(&update.id) {
            Some(existing) => existing.clone(),
            None => return Err(errFileNotFound.clone().into()),
        };
        existing.update(update.clone());
        g.caches.insert(update.id.clone(), existing.clone());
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
        let ctx = Context::Background();

        let objAPI = newObjectLayerFn();
        let objAPI = match objAPI {
            Some(objAPI) => objAPI,
            None => return,
        };

        // TODO(port): Go type assertion objAPI.(deleteAllStorager); assumes ObjectLayer exposes as_deleteAllStorager()
        let ez = match objAPI.as_any().downcast_ref::<erasureServerPools>() {
            Some(ez) => ez,
            None => {
                bugLogIf(&ctx, Some(&anyhow!("bucketMetacache: expected objAPI to be 'deleteAllStorager'")), &[]);
                return;
            }
        };

        // Go holds mu across the whole delete; a std lock cannot be held across `.await`, so the (now empty)
        // index is installed first and the data of the old caches is deleted afterwards.
        {
            let mut g = self.mu.write();
            g.updated = true;
            g.caches = HashMap::with_capacity(10);
            g.cachesRoot = HashMap::with_capacity(10);
        }
        // Delete all.
        ez.deleteAll(&ctx, minioMetaBucket, &metacachePrefixForID(&self.bucket, slashSeparator)).await;
    }

    // deleteCache will delete a specific cache and all files related to it across the cluster.
    pub async fn deleteCache(&self, id: &str) {
        let c = {
            let mut g = self.mu.write();
            let c = g.caches.get(id).cloned();
            if let Some(c) = &c {
                // Delete from root map.
                let mut list = g.cachesRoot.get(&c.root).cloned().unwrap_or_default();
                for i in 0..list.len() {
                    if id == list[i] {
                        list.remove(i);
                        break;
                    }
                }
                g.cachesRoot.insert(c.root.clone(), list);
                g.caches.remove(id);
                g.updated = true;
            }
            c
        };
        if let Some(c) = c {
            c.delete(&Context::Background()).await;
        }
    }
}
