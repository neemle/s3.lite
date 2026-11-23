use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::walk_cancel::WalkCancel;

// ListingMerge merges the entries of all sets into one sorted channel.
pub(super) struct ListingMerge {
    pub(super) pools: Arc<ErasureServerPools>,
    pub(super) cancel: Arc<WalkCancel>,
    pub(super) bucket: String,
}

impl ListingMerge {
pub(super) async fn run(self, entries: Vec<tokio::sync::mpsc::Receiver<MetaCacheEntry>>, merged_tx: tokio::sync::mpsc::Sender<MetaCacheEntry>, err_tx: tokio::sync::oneshot::Sender<Option<Error>>) {
        // defer close(errCh)
        // Merge all entries from all disks.
        // We leave quorum at 1, since entries are already resolved to have the desired quorum.
        // mergeEntryChannels will close 'merged' channel upon completion or cancellation.
        let mut entries = entries;
        let ctx = self.cancel.ctx.clone();
        let cancel = self.cancel.clone();
        let terminal_err = move |_: usize| -> Result<()> {
            if cancel.ctx.is_cancelled() {
                return Err(cancel.cause());
            }
            Ok(())
        };
        let (pools, bucket) = (self.pools.clone(), self.bucket.clone());
        let resolver_ctx = ctx.clone();
        let mut resolver = move |group: Vec<MetaCacheEntry>| -> BoxFuture<'_, Result<Option<MetaCacheEntry>>> {
            let (pools, ctx, bucket) = (pools.clone(), resolver_ctx.clone(), bucket.clone());
            Box::pin(async move {
                pools.engine().resolve_listing_group(&ctx, &bucket, group).await
            })
        };
        let mhost = self.pools.deps.metacache.host();
        let merged = merge_entry_channels_with_resolver(&*mhost, &ctx, MergeStreams { inputs: &mut entries, output: merged_tx, read_quorum: 1 }, MergeHooks { terminal_err: Some(&terminal_err), resolve: Some(&mut resolver) }).await;
        let _ = err_tx.send(merged.err());
    }
}
