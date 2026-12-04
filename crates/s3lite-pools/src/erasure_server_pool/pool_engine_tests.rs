//! The administration the pool layer calls, as a test double. The listing walks the drives of the pools
//! themselves - the same set listing and merge a node runs - so the listing of a bucket is read over real
//! metadata without a server; the routines no unit test of this crate starts answer an error instead.
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Weak;
use std::collections::VecDeque;
use crate::erasure_server_pool::listing_merge::ListingMerge;
use crate::erasure_server_pool::walk_cancel::WalkCancel;

pub(crate) struct TestEngine {
    pools: Weak<ErasureServerPools>,
    // What the decommission calls of the pool layer are answered with, in order, and what they asked for.
    decommission_answers: parking_lot::Mutex<VecDeque<Result<()>>>,
    decommission_calls: parking_lot::Mutex<Vec<i32>>,
    restart_calls: parking_lot::Mutex<Vec<usize>>,
    // What the groups of a listing that the sets could not settle are answered with, in order, and the names of the
    // entries of each group the merge handed over.
    resolution_answers: parking_lot::Mutex<VecDeque<Result<Option<MetaCacheEntry>>>>,
    resolved_groups: parking_lot::Mutex<Vec<Vec<String>>>,
    // The request that ends as soon as the next listing has answered, as a client does that hangs up while it waits.
    cancel_after_listing: parking_lot::Mutex<Option<Ctx>>,
}

impl TestEngine {
    /// Gives the pools the administration they ask for; once per pools instance, as in a node.
    pub(crate) fn install(pools: &Arc<ErasureServerPools>) -> Arc<TestEngine> {
        let engine = Arc::new(Self {
            pools: Arc::downgrade(pools),
            decommission_answers: Default::default(),
            decommission_calls: Default::default(),
            restart_calls: Default::default(),
            resolution_answers: Default::default(),
            resolved_groups: Default::default(),
            cancel_after_listing: Default::default(),
        });
        pools.install_engine(engine.clone());
        engine
    }

    /// Answers the next decommission calls of the pool layer in order; when the answers run out the
    /// administration says again that no pool of a test is being decommissioned.
    pub(crate) fn answer_decommission(&self, answers: Vec<Result<()>>) {
        *self.decommission_answers.lock() = answers.into();
    }

    /// Answers the next groups of a listing that its sets could not settle, in order; when the answers run out the
    /// administration says that a test listing holds nothing to resolve.
    pub(crate) fn answer_resolution(&self, answers: Vec<Result<Option<MetaCacheEntry>>>) {
        *self.resolution_answers.lock() = answers.into();
    }

    /// Ends `request` as soon as the next listing has answered, before the pool layer builds its page.
    pub(crate) fn cancel_after_the_listing(&self, request: Ctx) {
        *self.cancel_after_listing.lock() = Some(request);
    }

    /// The names of the entries of every group the merge of a listing handed over for resolution, in order.
    pub(crate) fn resolved_groups(&self) -> Vec<Vec<String>> {
        self.resolved_groups.lock().clone()
    }

    /// The pools the pool layer asked to decommission, in the order it asked.
    pub(crate) fn decommission_calls(&self) -> Vec<i32> {
        self.decommission_calls.lock().clone()
    }

    /// The pools whose interrupted decommission the pool layer asked to restart.
    pub(crate) fn restart_calls(&self) -> Vec<usize> {
        self.restart_calls.lock().clone()
    }

    fn pools(&self) -> Arc<ErasureServerPools> {
        self.pools.upgrade().expect("the pools outlive their administration")
    }
}

#[async_trait::async_trait]
impl PoolListing for TestEngine {
    async fn list_path(&self, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        let pools = self.pools();
        let entries = MetaCacheEntriesSorted::default();
        // A marker before the prefix lists from the prefix.
        if options.marker < options.prefix {
            options.marker = String::new();
        }
        // A marker outside the prefix, a limit of zero and a prefix that is the root list nothing; the bucket
        // still has to exist, which is what the answer of such a call is.
        let marker_outside_prefix = !options.marker.is_empty() && !options.prefix.is_empty() && !options.marker.starts_with(options.prefix.as_str());
        if marker_outside_prefix || options.limit == 0 || options.prefix.starts_with(SLASH_SEPARATOR) {
            let missing = pools.get_bucket_info(ctx, &options.bucket, BucketOptions::default()).await.err();
            return (entries, Some(missing.unwrap_or_else(|| anyhow::Error::new(s3lite_errkit::StreamEnd))));
        }
        // A slash delimiter lists one level; anything else lists everything below the prefix.
        options.include_directories = options.separator == SLASH_PATH_SEPARATOR;
        if (options.separator == SLASH_PATH_SEPARATOR || options.separator.is_empty()) && !options.recursive {
            options.recursive = options.separator != SLASH_PATH_SEPARATOR;
            options.separator = SLASH_PATH_SEPARATOR.to_string();
        } else {
            options.recursive = true;
        }
        options.parse_marker();
        if options.base_dir.is_empty() {
            options.base_dir = base_dir_from_prefix(&options.prefix);
        }
        // The double keeps no listing cache from one call to the next: every call walks the drives again.
        options.transient = true;
        options.set_filter();
        if context_canceled(ctx) {
            return (entries, ctx.err().map(Into::into));
        }
        let listed = self.list_in_place(&pools, ctx, options).await;
        if let Some(request) = self.cancel_after_listing.lock().take() {
            request.cancel();
        }
        listed
    }

    async fn resolve_listing_group(&self, _ctx: &Ctx, _bucket: &str, group: Vec<MetaCacheEntry>) -> Result<Option<MetaCacheEntry>> {
        // The merger asks only for a group holding a pending listing entry, which the sets leave when their drives
        // disagree about a name; the drives of a test answer with finished metadata unless a test makes them disagree.
        self.resolved_groups.lock().push(group.iter().map(|entry| entry.name.clone()).collect());
        self.resolution_answers.lock().pop_front().unwrap_or_else(|| Err(anyhow!("a test listing holds no pending entry to resolve")))
    }
}

impl TestEngine {
    // Lists on the drives of every set: the walk of the sets, their merge, and the filters of the request.
    async fn list_in_place(&self, pools: &Arc<ErasureServerPools>, ctx: &Ctx, options: &ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        let page = usize::try_from(options.limit).unwrap_or(0).max(1);
        let (filter_tx, filter_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(page);
        let list_ctx = ctx.child();
        let gathered = options.gather_results(&list_ctx, filter_rx);
        let mut walk = options.clone();
        if walk.lifecycle.is_none() {
            walk.stop_disk_at_limit = true;
        }
        let (walked, (mut entries, gather_error)) = tokio::join!(
            self.list_merged(pools, &list_ctx, walk, filter_tx),
            async {
                let page = gathered().await;
                list_ctx.cancel();
                page
            }
        );
        if let Err(err) = walked
            && !s3lite_ctx::is_canceled(&err)
        {
            return (entries, Some(err));
        }
        entries.reuse = true;
        let truncated = entries.len() as i64 > options.limit as i64 || gather_error.is_none();
        entries.truncate(options.limit as usize);
        if !truncated {
            return (entries, Some(anyhow::Error::new(s3lite_errkit::StreamEnd)));
        }
        (entries, None)
    }

    // The listing of every set of every pool, merged into one sorted stream of entries.
    async fn list_merged(&self, pools: &Arc<ErasureServerPools>, ctx: &Ctx, options: ListPathOptions, results: tokio::sync::mpsc::Sender<MetaCacheEntry>) -> Result<()> {
        let cancel = Arc::new(WalkCancel { ctx: ctx.child(), cause: parking_lot::Mutex::new(None) });
        let mut inputs = Vec::new();
        let mut sets = Vec::new();
        for (_pool_index, _set_index, set) in pools.all_sets() {
            let (out, rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(100);
            inputs.push(rx);
            let (task_ctx, task_options) = (ctx.clone(), options.clone());
            sets.push(tokio::spawn(async move {
                let listed = set.list_path(&task_ctx, task_options, &out).await;
                drop(out); // the merger treats the stream as exhausted only once it is closed
                listed
            }));
        }
        let (err_tx, err_rx) = tokio::sync::oneshot::channel::<Option<Error>>();
        let merge = ListingMerge { pools: pools.clone(), cancel: cancel.clone(), bucket: options.bucket.clone() };
        tokio::spawn(merge.run(inputs, results, err_tx));
        let merged = err_rx.await.unwrap_or(None);
        let failed = futures::future::join_all(sets).await.into_iter().filter_map(|joined| joined.ok().and_then(|listed| listed.err())).next();
        merged.or(failed).map_or(Ok(()), Err)
    }
}

#[async_trait::async_trait]
impl PoolBackground for TestEngine {
    async fn start_auto_heal(&self) {
        // No test replaces a drive of a pool, so there is nothing to heal in the background.
    }

    async fn restart_decommission(&self, _ctx: &Ctx, pool_index: usize) {
        // The routine of a decommission a node interrupted is restarted; a test watches which pools got asked.
        self.restart_calls.lock().push(pool_index);
    }
}

#[async_trait::async_trait]
impl PoolDeleteAllVersions for TestEngine {
    async fn delete_all_versions(&self, _ctx: &Ctx, bucket: &str, object: &str, _options: ObjectOptions) -> Result<ObjectInfo> {
        Err(anyhow!("the delete of every version of {bucket}/{object} belongs to the administration crate"))
    }
}

#[async_trait::async_trait]
impl PoolDecommissionControl for TestEngine {
    async fn decommission(&self, _ctx: &Ctx, indices: &[i32]) -> Result<()> {
        self.decommission_calls.lock().extend(indices.iter().copied());
        match self.decommission_answers.lock().pop_front() {
            Some(answer) => answer,
            None => Err(anyhow!("no pool of a test is decommissioned: {:?}", indices)),
        }
    }

    async fn decommission_cancel(&self, _ctx: &Ctx, index: i32) -> Result<()> {
        Err(anyhow!("no decommission of a test to cancel: pool {index}"))
    }

    fn is_decommission_running(&self) -> bool {
        false
    }

    async fn status(&self, _ctx: &Ctx, index: i32) -> Result<PoolStatus> {
        Err(anyhow!("no decommission of a test to report: pool {index}"))
    }

    async fn reload_pool_meta(&self, _ctx: &Ctx) -> Result<()> {
        Err(anyhow!("no pool metadata of a test was changed by a peer"))
    }
}

#[async_trait::async_trait]
impl PoolRebalanceControl for TestEngine {
    async fn init_rebalance_meta(&self, _ctx: &Ctx, _buckets: &[String]) -> Result<String> {
        Err(anyhow!("no rebalance of a test to start"))
    }

    async fn is_rebalance_started(&self, _ctx: &Ctx) -> bool {
        false
    }

    fn stop_rebalance(&self) -> Result<()> {
        Err(anyhow!("no rebalance of a test to stop"))
    }

    async fn save_rebalance_stats(&self, _ctx: &Ctx, pool_idx: usize, _options: RebalSaveOpts) -> Result<()> {
        Err(anyhow!("no rebalance of a test to persist: pool {pool_idx}"))
    }

    async fn load_rebalance_meta(&self, _ctx: &Ctx) -> Result<()> {
        Err(anyhow!("no rebalance metadata of a test to load"))
    }
}

impl PoolRebalanceRunner for TestEngine {
    fn start_rebalance(&self) {
        // No test asks the node to rebalance; starting a routine here would only hang the test.
    }
}
