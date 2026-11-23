use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::metacache_server_pool::mark_cache::{ensure_lock_alive, entry_set, listing_set_of};
use crate::metacache_server_pool::listed_file::ListedFile;
use crate::metacache_server_pool::current_state::CurrentState;

// The recovery of one complete same-name group of a listing, with the reads it has made (one per set).
pub struct GroupResolution<'a> {
    pub(super) pools: &'a ErasureServerPools,
    pub(super) bucket: &'a str,
    pub(super) object: String,
    pub(super) name: String,
    pub(super) reads: HashMap<usize, ListedFile>,
}

impl<'a> GroupResolution<'a> {
pub(super) fn new(pools: &'a ErasureServerPools, bucket: &'a str, name: String) -> Self {
        Self { pools, bucket, object: encode_dir_object(&name), name, reads: HashMap::new() }
    }

fn read_quorum_error(&self) -> Error {
        listing_read_quorum_error(self.bucket, &self.object)
    }

// The set that has to answer for the group: the first set a walk entry came from.
    fn source_of(group: &[MetaCacheEntry]) -> Result<Arc<ErasureObjects>> {
        group.iter().find_map(|entry| entry.listing_set.as_ref()).and_then(listing_set_of).ok_or_else(|| anyhow::Error::new(RequestError::InvalidArgument))
    }

// In a single pool every walk entry has to come from the set the object belongs to.
    fn check_placement(&self, group: &[MetaCacheEntry]) -> Result<()> {
        if !self.pools.single_pool() {
            return Ok(());
        }
        let target = self.pools.server_pools[0].get_hashed_set(&self.object);
        // Unexpected placement is not evidence of absence at the
        // current write target. Do not extend recovery to arbitrary sets.
        if group.iter().filter_map(entry_set).any(|set| !Arc::ptr_eq(&set, &target)) {
            return Err(self.read_quorum_error());
        }
        Ok(())
    }

// read (closure in Go): the answer of a set, read once.
    async fn read(&mut self, set: &Arc<ErasureObjects>) -> Result<ListedFile> {
        let key = Arc::as_ptr(set) as usize;
        if let Some(result) = self.reads.get(&key) {
            return Ok(result.clone());
        }
        let (file_info, absent) = set.read_listing_file_info(self.bucket, &self.object).await?;
        let result = ListedFile { file_info, absent };
        self.reads.insert(key, result.clone());
        Ok(result)
    }

// The reads of the group, under the listing read lock.
    async fn read_locked(&mut self, ctx: &Ctx, group: &[MetaCacheEntry], source: &Arc<ErasureObjects>) -> Result<CurrentState> {
        let lock_ctx = ctx.with_timeout(Duration::from_secs(5));
        let (lock, unlock) = match self.pools.listing_r_lock(&lock_ctx, self.bucket, &self.object, source).await {
            Ok(locked) => locked,
            Err(err) => {
                lock_ctx.cancel();
                return Err(err);
            }
        };
        let state = self.read_group(group, &lock).await;
        unlock().await;
        lock_ctx.cancel();
        state
    }

async fn read_group(&mut self, group: &[MetaCacheEntry], lock: &LockContext) -> Result<CurrentState> {
        let mut current_only = false;
        for set in group.iter().filter_map(entry_set) {
            let result = self.read(&set).await?;
            current_only = current_only || result.absent;
        }
        if !current_only {
            ensure_lock_alive(lock)?;
            return Ok(CurrentState { current_only, current: None });
        }
        // Migration publishes the replacement through the pooled write lock
        // before source cleanup. While this read lock is held, new publication
        // cannot pass these reads; any concurrent cleanup already has a copy.
        // Unknown pools still fail rather than being counted as absent.
        let mut current: Option<FileInfo> = None;
        for pool in self.pools.server_pools.iter() {
            let hashed_set = pool.get_hashed_set(&self.object);
            let result = self.read(&hashed_set).await?;
            if result.absent {
                continue;
            }
            // Match latest GET: newest ModTime, then lowest pool index.
            if current.as_ref().is_none_or(|newest| result.file_info.mod_time.is_after(newest.mod_time)) {
                current = Some(result.file_info);
            }
        }
        ensure_lock_alive(lock)?;
        Ok(CurrentState { current_only, current })
    }

// All FileInfo values above are owned decoded results. Encoding and merge
    // allocation happen after RUnlock, as do all stream sends and cache RPCs.
    // encode (closure in Go)
    fn encode(&self, file_info: FileInfo) -> Result<Option<MetaCacheEntry>> {
        let mut xl_meta = XlMetaV2::with_settings(self.pools.deps.xl.xl_meta_settings());
        if xl_meta.add_version(file_info).is_err() {
            return Err(self.read_quorum_error());
        }
        let mut entry = MetaCacheEntry { name: self.name.clone(), reusable: true, ..Default::default() };
        let metadata = xl_meta.append_to(meta_data_pool_get());
        entry.cached = Some(Box::new(xl_meta));
        entry.metadata = metadata?;
        Ok(Some(entry))
    }

// The versions one walk entry (or the set's own read for it) contributes to the merge.
    fn entry_versions(&self, entry: &mut MetaCacheEntry) -> Result<Vec<XlMetaV2ShallowVersion>> {
        if let Some(set) = entry_set(entry) {
            let file_info = self.reads[&(Arc::as_ptr(&set) as usize)].file_info.clone();
            let mut xl_meta = XlMetaV2::with_settings(self.pools.deps.xl.xl_meta_settings());
            if xl_meta.add_version(file_info).is_err() {
                return Err(self.read_quorum_error());
            }
            return Ok(xl_meta.versions.clone());
        }
        let Ok(xl_meta) = entry.xlmeta() else {
            return Err(self.read_quorum_error());
        };
        Ok(xl_meta.versions.clone())
    }

pub(super) async fn resolve(&mut self, ctx: &Ctx, group: &mut [MetaCacheEntry]) -> Result<Option<MetaCacheEntry>> {
        let source = Self::source_of(group)?;
        self.check_placement(group)?;
        let state = self.read_locked(ctx, group, &source).await?;
        if state.current_only {
            // Replace the whole group: no stale live copy or marker can override
            // this current global decision.
            return state.current.map_or(Ok(None), |file_info| self.encode(file_info));
        }
        let mut versions: Vec<Vec<XlMetaV2ShallowVersion>> = Vec::with_capacity(group.len());
        for entry in group.iter_mut() {
            versions.push(self.entry_versions(entry)?);
        }
        // Preserve the existing cross-pool merge rule for recovered live metadata
        // and delete markers when no source was strictly absent.
        let xl_meta = XlMetaV2 { versions: merge_xlv2_versions(1, true, 0, &versions), ..Default::default() };
        // Do not retain shallow versions referencing reusable input buffers.
        let mut resolved = MetaCacheEntry { name: self.name.clone(), reusable: true, ..Default::default() };
        resolved.metadata = xl_meta.append_to(meta_data_pool_get())?;
        Ok(Some(resolved))
    }
}
