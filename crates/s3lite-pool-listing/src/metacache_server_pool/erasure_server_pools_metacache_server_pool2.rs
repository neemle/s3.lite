use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;
use tokio::sync::mpsc::{Receiver, Sender};
use crate::metacache_server_pool::group_resolution::GroupResolution;
use crate::metacache_server_pool::set_listing_errors::SetListingErrors;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsMetacacheServerPool2 {
    // Recovers a complete same-name group (see resolveListingGroup).
    async fn resolve_listing_group_inner(&self, ctx: &Ctx, bucket: &str, group: &mut [MetaCacheEntry]) -> Result<Option<MetaCacheEntry>>;
    // One task per set (Go: one goroutine per set). The set listing blocks its thread while it reads the drive pipes
    // (`s3lite_rt::blocking`); polled in the merger's own task it left the merger parked on a wake-up that was never
    // delivered, so a listing over two or more sets hung until the client gave up.
    fn spawn_set_listings(&self, list_ctx: &Ctx, options: &ListPathOptions, outcomes: &Arc<SetListingErrors>) -> (Vec<Receiver<MetaCacheEntry>>, Vec<tokio::task::JoinHandle<()>>);
    // listMerged will list across all sets and return a merged results stream.
    // The result channel is closed when no more results are expected.
    // TODO(port): receiver is &Arc<Self> to match listPath/listAndSave callers.
    async fn list_merged(self: &Arc<Self>, ctx: &Ctx, options: ListPathOptions, results: Sender<MetaCacheEntry>) -> Result<()>;
}

impl ErasureServerPoolsMetacacheServerPool2 for ErasureServerPools {
    // Recovers a complete same-name group (see resolveListingGroup).
    async fn resolve_listing_group_inner(&self, ctx: &Ctx, bucket: &str, group: &mut [MetaCacheEntry]) -> Result<Option<MetaCacheEntry>> {
        let Some(first) = group.first() else {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        };
        GroupResolution::new(self, bucket, first.name.clone()).resolve(ctx, group).await
    }

    // One task per set (Go: one goroutine per set). The set listing blocks its thread while it reads the drive pipes
    // (`s3lite_rt::blocking`); polled in the merger's own task it left the merger parked on a wake-up that was never
    // delivered, so a listing over two or more sets hung until the client gave up.
    fn spawn_set_listings(&self, list_ctx: &Ctx, options: &ListPathOptions, outcomes: &Arc<SetListingErrors>) -> (Vec<Receiver<MetaCacheEntry>>, Vec<tokio::task::JoinHandle<()>>) {
        let mut inputs: Vec<Receiver<MetaCacheEntry>> = Vec::new();
        let mut set_tasks: Vec<tokio::task::JoinHandle<()>> = Vec::new();
        // Ask all sets and merge entries.
        for set in self.server_pools.iter().flat_map(|pool| pool.sets.iter()) {
            let (set_tx, set_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(100);
            inputs.push(set_rx);
            let index = outcomes.add_set();
            let (set, task_ctx, task_options, task_outcomes) = (set.clone(), list_ctx.clone(), options.clone(), outcomes.clone());
            set_tasks.push(tokio::spawn(async move {
                let result = set.list_path(&task_ctx, task_options, &set_tx).await;
                task_outcomes.record(index, result);
                // The merger must observe the terminal error before treating
                // this stream as exhausted and advancing to another pool.
                drop(set_tx); // xioutil.SafeClose(innerResults)
            }));
        }
        (inputs, set_tasks)
    }

    // listMerged will list across all sets and return a merged results stream.
    // The result channel is closed when no more results are expected.
    // TODO(port): receiver is &Arc<Self> to match listPath/listAndSave callers.
    async fn list_merged(self: &Arc<Self>, ctx: &Ctx, options: ListPathOptions, results: Sender<MetaCacheEntry>) -> Result<()> {
        let outcomes = Arc::new(SetListingErrors::new());
        let list_ctx = ctx.child();
        let (mut inputs, set_tasks) = self.spawn_set_listings(&list_ctx, &options, &outcomes);

        // Gather results to a single channel.
        // Quorum is one since we are merging across sets.
        let terminal_outcomes = outcomes.clone();
        let terminal_err = move |index: usize| terminal_outcomes.terminal_error(index);
        let mut resolver = |group: Vec<MetaCacheEntry>| -> BoxFuture<'_, Result<Option<MetaCacheEntry>>> {
            let pools = self.clone();
            let bucket = options.bucket.clone();
            let resolver_ctx = ctx.clone();
            Box::pin(async move { pools.resolve_listing_group(&resolver_ctx, &bucket, group).await })
        };
        let merge_fut = async {
            let merged = merge_entry_channels_with_resolver(&*self.deps.metacache.host, ctx, MergeStreams { inputs: &mut inputs, output: results, read_quorum: 1 }, MergeHooks { terminal_err: Some(&terminal_err), resolve: Some(&mut resolver) }).await;
            list_ctx.cancel();
            merged
        };
        let (merged, joined) = tokio::join!(merge_fut, futures::future::join_all(set_tasks));
        list_ctx.cancel();
        for (index, task) in joined.into_iter().enumerate() {
            if let Err(failure) = task {
                outcomes.mark_task_failed(index, &failure);
            }
        }

        outcomes.conclude(ctx, merged)
    }
}
