use crate::prelude::*;
use super::*;

impl DataUsageEntry {
    // addChild will add a child based on its hash.
    // If it already exists it will not be added again.
    pub fn add_child(&mut self, hash: &DataUsageHash) {
        let e = self;
        if e.children.contains(&hash.key()) {
            return;
        }
        e.children.insert(hash.key());
    }

    // Create a clone of the entry.
    pub fn clone_(&self) -> DataUsageEntry {
        let mut e = self.clone();
        // We operate on a copy from the receiver.
        let ch: DataUsageHashMap = self.children.iter().cloned().collect();
        e.children = ch;

        if let Some(ats) = &self.all_tier_stats {
            e.all_tier_stats = Some(ats.clone_());
        }
        e
    }
}

impl DataUsageCache {
    // find a path in the cache.
    // Returns nil if not found.
    pub fn find(&self, path: &str) -> Option<DataUsageEntry> {
        let due = self.cache.get(&hash_path(path).key());
        due.map(std::clone::Clone::clone)
    }

    // isCompacted returns whether an entry is compacted.
    // Returns false if not found.
    pub fn is_compacted(&self, h: &DataUsageHash) -> bool {
        self.cache.get(&h.key()).is_some_and(|due| due.compacted)
    }

    // findChildrenCopy returns a copy of the children of the supplied hash.
    pub fn find_children_copy(&self, h: &DataUsageHash) -> DataUsageHashMap {
        let ch = self.cache.get(&h.string()).map(|e| e.children.clone()).unwrap_or_default();
        let mut res: DataUsageHashMap = DataUsageHashMap::with_capacity(ch.len());
        for k in ch.iter() {
            res.insert(k.clone());
        }
        res
    }

    // searchParent will search for the parent of h.
    // This is an O(N*N) operation if there is no parent or it cannot be guessed.
    pub fn search_parent(&self, h: &DataUsageHash) -> Option<DataUsageHash> {
        let want = h.key();
        if let Some(index) = want.rfind('/')
            && let Some(v) = self.find(&want[..index]) {
                let ok = v.children.contains(&want);
                if ok {
                    let found = hash_path(&want[..index]);
                    return Some(found);
                }
            }
        for (k, v) in self.cache.iter() {
            let ok = v.children.contains(&want);
            if ok {
                let found = DataUsageHash(k.clone());
                return Some(found);
            }
        }
        None
    }

    // deleteRecursive will delete an entry recursively, but not change its parent.
    pub fn delete_recursive(&mut self, h: &DataUsageHash) {
        if let Some(existing) = self.cache.get(&h.string()).cloned() {
            // Delete first if there should be a loop.
            self.cache.remove(&h.key());
            for child in existing.children.iter() {
                self.delete_recursive(&DataUsageHash(child.clone()));
            }
        }
    }

    // replace will add or replace an entry in the cache.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn replace(&mut self, path: &str, parent: &str, e: DataUsageEntry) {
        let hash = hash_path(path);
        if self.cache.is_empty() {
            self.cache = HashMap::with_capacity(100);
        }
        self.cache.insert(hash.key(), e);
        if parent != "" {
            let phash = hash_path(parent);
            let mut p = self.cache.get(&phash.key()).cloned().unwrap_or_default();
            p.add_child(&hash);
            self.cache.insert(phash.key(), p);
        }
    }

    // replaceHashed add or replaces an entry to the cache based on its hash.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn replace_hashed(&mut self, hash: &DataUsageHash, parent: Option<&DataUsageHash>, e: DataUsageEntry) {
        if self.cache.is_empty() {
            self.cache = HashMap::with_capacity(100);
        }
        self.cache.insert(hash.key(), e);
        if let Some(parent) = parent {
            let mut p = self.cache.get(&parent.key()).cloned().unwrap_or_default();
            p.add_child(hash);
            self.cache.insert(parent.key(), p);
        }
    }

    // copyWithChildren will copy entry with hash from src if it exists along with any children.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn copy_with_children(&mut self, source: &DataUsageCache, hash: &DataUsageHash, parent: Option<&DataUsageHash>) {
        if self.cache.is_empty() {
            self.cache = HashMap::with_capacity(100);
        }
        let e = match source.cache.get(&hash.string()) {
            Some(e) => e.clone(),
            None => return,
        };
        self.cache.insert(hash.key(), e.clone());
        for ch in e.children.iter() {
            if *ch == hash.key() {
                scanner_log_if(&GLOBAL_CONTEXT, anyhow!("dataUsageCache.copyWithChildren: Circular reference"), &[]);
                return;
            }
            self.copy_with_children(source, &DataUsageHash(ch.clone()), Some(hash));
        }
        if let Some(parent) = parent {
            let mut p = self.cache.get(&parent.key()).cloned().unwrap_or_default();
            p.add_child(hash);
            self.cache.insert(parent.key(), p);
        }
    }

    // reduceChildrenOf will reduce the recursive number of children to the limit
    // by compacting the children with the least number of objects.
    pub fn reduce_children_of(&mut self, path: &DataUsageHash, limit: usize, compact_self: bool) {
        let d = self;
        let Some(e) = d.cache.get(&path.key()).cloned() else {
            return;
        };
        if e.compacted {
            return;
        }
        // If direct children have more, compact all.
        if e.children.len() > limit && compact_self {
            let mut flat = d.size_recursive(&path.key()).unwrap();
            flat.compacted = true;
            d.delete_recursive(path);
            d.replace_hashed(path, None, flat);
            return;
        }
        let total_ = d.total_children_rec(&path.key());
        if total_ < limit {
            return;
        }

        // Appears to be printed with _S3LITE_SERVER_DEBUG=off
        // console.Debugf(" %d children found, compacting %v\n", total_, path)

        let mut leaves: Vec<CompactLeaf> = Vec::with_capacity(total_);
        // Collect current leaves that have children, adding path recursively.
        collect_compact_leaves(d, &mut leaves, path.clone());
        leaves.sort_by(|a, b| a.objects.cmp(&b.objects));
        d.compact_leaves(leaves, path, total_ as i64 - limit as i64, compact_self);
    }

    // compactLeaves compacts the leaves with the fewest objects first until `remove` children are gone.
    fn compact_leaves(&mut self, mut leaves: Vec<CompactLeaf>, path: &DataUsageHash, mut remove: i64, compact_self: bool) {
        let d = self;
        while remove > 0 && leaves.len() > 0 {
            // Remove top entry.
            let candidate = leaves[0].path.clone();
            if candidate == *path && !compact_self {
                // We should be the biggest,
                // if we cannot compact ourself, we are done.
                break;
            }
            let removing = d.total_children_rec(&candidate.key());
            let Some(mut flat) = d.size_recursive(&candidate.key()) else {
                leaves.remove(0);
                continue;
            };
            // Appears to be printed with _S3LITE_SERVER_DEBUG=off
            // console.Debugf("compacting %v, removing %d children\n", candidate, removing)

            flat.compacted = true;
            d.delete_recursive(&candidate);
            d.replace_hashed(&candidate, None, flat);

            // Remove top entry and subtract removed children.
            remove -= removing as i64;
            leaves.remove(0);
        }
    }

    // forceCompact will force compact the cache of the top entry.
    // If the number of children is more than limit*100, it will compact self.
    // When above the limit a cleanup will also be performed to remove any possible abandoned entries.
    pub fn force_compact(&mut self, limit: usize) {
        let d = self;
        if d.cache.len() <= limit {
            return;
        }
        let top = hash_path(&d.info.name).key();
        let Some(top_e) = d.find(&top) else {
            scanner_log_if(&GLOBAL_CONTEXT, anyhow!("forceCompact: root not found"), &[]);
            return;
        };
        // If off by 2 orders of magnitude, compact self and log error.
        if top_e.children.len() > DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS {
            // If we still have too many children, compact self.
            scanner_log_once_if(
                &GLOBAL_CONTEXT,
                anyhow!("forceCompact: {:?} has {} children. Force compacting. Expect reduced scanner performance", d.info.name, top_e.children.len()),
                &d.info.name, &[],
            );
            let nm = hash_path(&d.info.name);
            d.reduce_children_of(&nm, limit, true);
        }
        if d.cache.len() <= limit {
            return;
        }
        d.remove_abandoned(top, &top_e);
    }

    // removeAbandoned deletes every entry that cannot be reached from the top entry.
    fn remove_abandoned(&mut self, top: String, top_e: &DataUsageEntry) {
        let d = self;
        // Check for abandoned entries.
        let mut found: HashSet<String> = HashSet::with_capacity(d.cache.len());

        // Mark all children recursively
        found.insert(top);
        mark_reachable(&d.cache, &mut found, top_e);

        // Delete all entries not found.
        d.cache.retain(|k, _| found.contains(k));
    }

}

impl DataUsageHash {
    // String returns a human readable representation of the string.
    pub fn string(&self) -> String {
        self.0.clone()
    }

    // Key returns the key.
    pub fn key(&self) -> String {
        self.0.clone()
    }
}

impl DataUsageCache {
    pub fn flatten_childrens(&self, root: &DataUsageEntry) -> HashMap<String, DataUsageEntry> {
        let mut m: HashMap<String, DataUsageEntry> = HashMap::new();
        for id in root.children.iter() {
            let mut e = self.cache.get(id).cloned().unwrap_or_default();
            if e.children.len() > 0 {
                e = self.flatten(e);
            }
            m.insert(id.clone(), e);
        }
        m
    }

    // flatten all children of the root into the root element and return it.
    pub fn flatten(&self, root: DataUsageEntry) -> DataUsageEntry {
        let mut root = root;
        let children: Vec<String> = root.children.iter().cloned().collect();
        for id in children.iter() {
            let mut e = self.cache.get(id).cloned().unwrap_or_default();
            if e.children.len() > 0 {
                e = self.flatten(e);
            }
            root.merge(e);
        }
        root.children = DataUsageHashMap::default(); // nil
        root
    }
}

// compactLeaf - a compaction candidate: an entry with children and the number of objects below it.
struct CompactLeaf {
    objects: u64,
    path: DataUsageHash,
}

// collectCompactLeaves adds `path` and, recursively, all of its descendants that have children.
fn collect_compact_leaves(d: &DataUsageCache, leaves: &mut Vec<CompactLeaf>, path: DataUsageHash) {
    let Some(e) = d.cache.get(&path.key()) else {
        return;
    };
    if e.children.len() == 0 {
        return;
    }
    let size = d.size_recursive(&path.key()).unwrap();
    leaves.push(CompactLeaf { objects: size.objects, path: path });
    for ch in e.children.iter() {
        collect_compact_leaves(d, leaves, DataUsageHash(ch.clone()));
    }
}

// markReachable records the keys of all descendants of `entry`.
fn mark_reachable(cache: &HashMap<String, DataUsageEntry>, found: &mut HashSet<String>, entry: &DataUsageEntry) {
    for k in entry.children.iter() {
        found.insert(k.clone());
        if let Some(ch) = cache.get(k) {
            mark_reachable(cache, found, ch);
        }
    }
}
