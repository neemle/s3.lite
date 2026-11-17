use crate::prelude::*;
use std::io::{Read, Write};
use chrono::{DateTime, Utc};
use rand::RngExt;
use tokio_util::sync::CancellationToken;
use tokio::sync::mpsc;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use super::*;

impl dataUsageEntry {
    // addChild will add a child based on its hash.
    // If it already exists it will not be added again.
    pub fn addChild(&mut self, hash: &dataUsageHash) {
        let e = self;
        if e.Children.contains(&hash.Key()) {
            return;
        }
        e.Children.insert(hash.Key());
    }

    // Create a clone of the entry.
    pub fn clone_(&self) -> dataUsageEntry {
        let mut e = self.clone();
        // We operate on a copy from the receiver.
        let ch: dataUsageHashMap = self.Children.iter().cloned().collect();
        e.Children = ch;

        if let Some(ats) = &self.AllTierStats {
            e.AllTierStats = Some(ats.clone_());
        }
        e
    }
}

impl dataUsageCache {
    // find a path in the cache.
    // Returns nil if not found.
    pub fn find(&self, path: &str) -> Option<dataUsageEntry> {
        let due = self.Cache.get(&hashPath(path).Key());
        due.map(std::clone::Clone::clone)
    }

    // isCompacted returns whether an entry is compacted.
    // Returns false if not found.
    pub fn isCompacted(&self, h: &dataUsageHash) -> bool {
        self.Cache.get(&h.Key()).is_some_and(|due| due.Compacted)
    }

    // findChildrenCopy returns a copy of the children of the supplied hash.
    pub fn findChildrenCopy(&self, h: &dataUsageHash) -> dataUsageHashMap {
        let ch = self.Cache.get(&h.String()).map(|e| e.Children.clone()).unwrap_or_default();
        let mut res: dataUsageHashMap = dataUsageHashMap::with_capacity(ch.len());
        for k in ch.iter() {
            res.insert(k.clone());
        }
        res
    }

    // searchParent will search for the parent of h.
    // This is an O(N*N) operation if there is no parent or it cannot be guessed.
    pub fn searchParent(&self, h: &dataUsageHash) -> Option<dataUsageHash> {
        let want = h.Key();
        if let Some(idx) = want.rfind('/')
            && let Some(v) = self.find(&want[..idx]) {
                let ok = v.Children.contains(&want);
                if ok {
                    let found = hashPath(&want[..idx]);
                    return Some(found);
                }
            }
        for (k, v) in self.Cache.iter() {
            let ok = v.Children.contains(&want);
            if ok {
                let found = dataUsageHash(k.clone());
                return Some(found);
            }
        }
        None
    }

    // deleteRecursive will delete an entry recursively, but not change its parent.
    pub fn deleteRecursive(&mut self, h: &dataUsageHash) {
        if let Some(existing) = self.Cache.get(&h.String()).cloned() {
            // Delete first if there should be a loop.
            self.Cache.remove(&h.Key());
            for child in existing.Children.iter() {
                self.deleteRecursive(&dataUsageHash(child.clone()));
            }
        }
    }

    // replace will add or replace an entry in the cache.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn replace(&mut self, path: &str, parent: &str, e: dataUsageEntry) {
        let hash = hashPath(path);
        if self.Cache.is_empty() {
            self.Cache = HashMap::with_capacity(100);
        }
        self.Cache.insert(hash.Key(), e);
        if parent != "" {
            let phash = hashPath(parent);
            let mut p = self.Cache.get(&phash.Key()).cloned().unwrap_or_default();
            p.addChild(&hash);
            self.Cache.insert(phash.Key(), p);
        }
    }

    // replaceHashed add or replaces an entry to the cache based on its hash.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn replaceHashed(&mut self, hash: &dataUsageHash, parent: Option<&dataUsageHash>, e: dataUsageEntry) {
        if self.Cache.is_empty() {
            self.Cache = HashMap::with_capacity(100);
        }
        self.Cache.insert(hash.Key(), e);
        if let Some(parent) = parent {
            let mut p = self.Cache.get(&parent.Key()).cloned().unwrap_or_default();
            p.addChild(hash);
            self.Cache.insert(parent.Key(), p);
        }
    }

    // copyWithChildren will copy entry with hash from src if it exists along with any children.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn copyWithChildren(&mut self, src: &dataUsageCache, hash: &dataUsageHash, parent: Option<&dataUsageHash>) {
        if self.Cache.is_empty() {
            self.Cache = HashMap::with_capacity(100);
        }
        let e = match src.Cache.get(&hash.String()) {
            Some(e) => e.clone(),
            None => return,
        };
        self.Cache.insert(hash.Key(), e.clone());
        for ch in e.Children.iter() {
            if *ch == hash.Key() {
                scannerLogIf(&GlobalContext, anyhow!("dataUsageCache.copyWithChildren: Circular reference"), &[]);
                return;
            }
            self.copyWithChildren(src, &dataUsageHash(ch.clone()), Some(hash));
        }
        if let Some(parent) = parent {
            let mut p = self.Cache.get(&parent.Key()).cloned().unwrap_or_default();
            p.addChild(hash);
            self.Cache.insert(parent.Key(), p);
        }
    }

    // reduceChildrenOf will reduce the recursive number of children to the limit
    // by compacting the children with the least number of objects.
    pub fn reduceChildrenOf(&mut self, path: &dataUsageHash, limit: usize, compactSelf: bool) {
        let d = self;
        let Some(e) = d.Cache.get(&path.Key()).cloned() else {
            return;
        };
        if e.Compacted {
            return;
        }
        // If direct children have more, compact all.
        if e.Children.len() > limit && compactSelf {
            let mut flat = d.sizeRecursive(&path.Key()).unwrap();
            flat.Compacted = true;
            d.deleteRecursive(path);
            d.replaceHashed(path, None, flat);
            return;
        }
        let total_ = d.totalChildrenRec(&path.Key());
        if total_ < limit {
            return;
        }

        // Appears to be printed with _S3LITE_SERVER_DEBUG=off
        // console.Debugf(" %d children found, compacting %v\n", total_, path)

        let mut leaves: Vec<compactLeaf> = Vec::with_capacity(total_);
        // Collect current leaves that have children, adding path recursively.
        collectCompactLeaves(d, &mut leaves, path.clone());
        leaves.sort_by(|a, b| a.objects.cmp(&b.objects));
        d.compactLeaves(leaves, path, total_ as i64 - limit as i64, compactSelf);
    }

    // compactLeaves compacts the leaves with the fewest objects first until `remove` children are gone.
    fn compactLeaves(&mut self, mut leaves: Vec<compactLeaf>, path: &dataUsageHash, mut remove: i64, compactSelf: bool) {
        let d = self;
        while remove > 0 && leaves.len() > 0 {
            // Remove top entry.
            let candidate = leaves[0].path.clone();
            if candidate == *path && !compactSelf {
                // We should be the biggest,
                // if we cannot compact ourself, we are done.
                break;
            }
            let removing = d.totalChildrenRec(&candidate.Key());
            let Some(mut flat) = d.sizeRecursive(&candidate.Key()) else {
                leaves.remove(0);
                continue;
            };
            // Appears to be printed with _S3LITE_SERVER_DEBUG=off
            // console.Debugf("compacting %v, removing %d children\n", candidate, removing)

            flat.Compacted = true;
            d.deleteRecursive(&candidate);
            d.replaceHashed(&candidate, None, flat);

            // Remove top entry and subtract removed children.
            remove -= removing as i64;
            leaves.remove(0);
        }
    }

    // forceCompact will force compact the cache of the top entry.
    // If the number of children is more than limit*100, it will compact self.
    // When above the limit a cleanup will also be performed to remove any possible abandoned entries.
    pub fn forceCompact(&mut self, limit: usize) {
        let d = self;
        if d.Cache.len() <= limit {
            return;
        }
        let top = hashPath(&d.Info.Name).Key();
        let Some(topE) = d.find(&top) else {
            scannerLogIf(&GlobalContext, anyhow!("forceCompact: root not found"), &[]);
            return;
        };
        // If off by 2 orders of magnitude, compact self and log error.
        if topE.Children.len() > dataScannerForceCompactAtFolders {
            // If we still have too many children, compact self.
            scannerLogOnceIf(
                &GlobalContext,
                anyhow!("forceCompact: {:?} has {} children. Force compacting. Expect reduced scanner performance", d.Info.Name, topE.Children.len()),
                &d.Info.Name, &[],
            );
            let nm = hashPath(&d.Info.Name);
            d.reduceChildrenOf(&nm, limit, true);
        }
        if d.Cache.len() <= limit {
            return;
        }
        d.removeAbandoned(top, &topE);
    }

    // removeAbandoned deletes every entry that cannot be reached from the top entry.
    fn removeAbandoned(&mut self, top: String, topE: &dataUsageEntry) {
        let d = self;
        // Check for abandoned entries.
        let mut found: HashSet<String> = HashSet::with_capacity(d.Cache.len());

        // Mark all children recursively
        found.insert(top);
        markReachable(&d.Cache, &mut found, topE);

        // Delete all entries not found.
        d.Cache.retain(|k, _| found.contains(k));
    }

    // StringAll returns a detailed string representation of all entries in the cache.
    pub fn StringAll(&self) -> String {
        // Remove bloom filter from print.
        let mut s = format!("info:{:?}\n", self.Info);
        for (k, v) in self.Cache.iter() {
            s += &format!("\t{}: {:?}\n", k, v);
        }
        s.trim().to_string()
    }
}

impl dataUsageHash {
    // String returns a human readable representation of the string.
    pub fn String(&self) -> String {
        self.0.clone()
    }

    // Key returns the key.
    pub fn Key(&self) -> String {
        self.0.clone()
    }
}

impl dataUsageCache {
    pub fn flattenChildrens(&self, root: &dataUsageEntry) -> HashMap<String, dataUsageEntry> {
        let mut m: HashMap<String, dataUsageEntry> = HashMap::new();
        for id in root.Children.iter() {
            let mut e = self.Cache.get(id).cloned().unwrap_or_default();
            if e.Children.len() > 0 {
                e = self.flatten(e);
            }
            m.insert(id.clone(), e);
        }
        m
    }

    // flatten all children of the root into the root element and return it.
    pub fn flatten(&self, root: dataUsageEntry) -> dataUsageEntry {
        let mut root = root;
        let children: Vec<String> = root.Children.iter().cloned().collect();
        for id in children.iter() {
            let mut e = self.Cache.get(id).cloned().unwrap_or_default();
            if e.Children.len() > 0 {
                e = self.flatten(e);
            }
            root.merge(e);
        }
        root.Children = dataUsageHashMap::default(); // nil
        root
    }
}

// compactLeaf - a compaction candidate: an entry with children and the number of objects below it.
struct compactLeaf {
    objects: u64,
    path: dataUsageHash,
}

// collectCompactLeaves adds `path` and, recursively, all of its descendants that have children.
fn collectCompactLeaves(d: &dataUsageCache, leaves: &mut Vec<compactLeaf>, path: dataUsageHash) {
    let Some(e) = d.Cache.get(&path.Key()) else {
        return;
    };
    if e.Children.len() == 0 {
        return;
    }
    let sz = d.sizeRecursive(&path.Key()).unwrap();
    leaves.push(compactLeaf { objects: sz.Objects, path: path });
    for ch in e.Children.iter() {
        collectCompactLeaves(d, leaves, dataUsageHash(ch.clone()));
    }
}

// markReachable records the keys of all descendants of `entry`.
fn markReachable(cache: &HashMap<String, dataUsageEntry>, found: &mut HashSet<String>, entry: &dataUsageEntry) {
    for k in entry.Children.iter() {
        found.insert(k.clone());
        if let Some(ch) = cache.get(k) {
            markReachable(cache, found, ch);
        }
    }
}
