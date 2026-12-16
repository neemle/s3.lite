use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use std::sync::atomic::AtomicBool;
use tokio::sync::mpsc::{Receiver, Sender};
use crate::metacache_server_pool::listing_terminal::ListingTerminal;
use crate::metacache_server_pool::returned_flag::ReturnedFlag;
use crate::metacache_server_pool::entry_forwarder::EntryForwarder;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsMetacacheServerPool3 {
    async fn list_and_save(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>);
    // The record of the listing that is kept in step with the peer owning its cache.
    fn listing_record(&self, options: &ListPathOptions, list_ctx: &Ctx) -> Arc<MetaCacheRPC>;
    // Persists the listing: the saver writes the cache blocks it is sent, and records a failure of its own.
    fn spawn_cache_writer(saver: Arc<ErasureObjects>, list_ctx: &Ctx, metadata: Arc<MetaCacheRPC>, blocks: Receiver<MetaCacheEntry>);
    // Picks the pool and set that persist the listing (the listing id is the object name there), or fails when no pool
    // has room; then the listing is not persisted.
    async fn pick_listing_saver(&self, ctx: &Ctx, options: &mut ListPathOptions) -> Result<Arc<ErasureObjects>>;
    // Runs the merged listing of all sets in the background and publishes how it ended.
    fn spawn_merged_listing(self: &Arc<Self>, list_ctx: &Ctx, options: ListPathOptions, merged: Sender<MetaCacheEntry>, terminal: Arc<ListingTerminal>);
}

impl ErasureServerPoolsMetacacheServerPool3 for ErasureServerPools {
    async fn list_and_save(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        let saver = match self.pick_listing_saver(ctx, options).await {
            Ok(saver) => saver,
            Err(err) => return (MetaCacheEntriesSorted::default(), Some(err)),
        };

        // Disconnect from call above, but cancel on exit.
        let list_ctx = GLOBAL_CONTEXT.child();
        let (save_tx, save_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(METACACHE_BLOCK_SIZE);
        let (merged_tx, merged_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(METACACHE_BLOCK_SIZE);
        let (results_tx, results_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(options.limit as usize);

        let filtered_results = options.gather_results(ctx, results_rx);

        let metadata = self.listing_record(options, &list_ctx);

        // Save listing...
        Self::spawn_cache_writer(saver, &list_ctx, metadata.clone(), save_rx);

        let terminal = Arc::new(ListingTerminal::new(metadata));
        self.spawn_merged_listing(&list_ctx, options.clone(), merged_tx, terminal.clone());

        // Keep track of when we return since we no longer have to send entries to output.
        let returned_flag = ReturnedFlag(Arc::new(AtomicBool::new(false)));
        // Write listing to results and saver.
        tokio::spawn(EntryForwarder {
            options: options.clone(),
            ctx: ctx.clone(),
            caller_returned: returned_flag.0.clone(),
            terminal: terminal.clone(),
            input: merged_rx,
            results: Some(results_tx),
            saver: save_tx,
        }.run());

        let (entries, err) = filtered_results().await;
        terminal.final_page(entries, err).await
    }

    // The record of the listing that is kept in step with the peer owning its cache.
    fn listing_record(&self, options: &ListPathOptions, list_ctx: &Ctx) -> Arc<MetaCacheRPC> {
        let peer = metacache_peer(self.deps.notify.notification_sys.rest_client_from_hash(&path_join(&[&options.bucket, &options.prefix])), &self.deps.metacache);
        Arc::new(MetaCacheRPC::new(options.clone(), options.new_metacache(), peer, list_ctx.clone()))
    }

    // Persists the listing: the saver writes the cache blocks it is sent, and records a failure of its own.
    fn spawn_cache_writer(saver: Arc<ErasureObjects>, list_ctx: &Ctx, metadata: Arc<MetaCacheRPC>, blocks: Receiver<MetaCacheEntry>) {
        let writer_ctx = list_ctx.clone();
        tokio::spawn(async move {
            let saved = saver.save_meta_cache_stream(&writer_ctx, &metadata, blocks).await;
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if let Err(err) = saved {
                metadata.set_err(&err.to_string()).await;
            }
            writer_ctx.cancel();
        });
    }

    // Picks the pool and set that persist the listing (the listing id is the object name there), or fails when no pool
    // has room; then the listing is not persisted.
    async fn pick_listing_saver(&self, ctx: &Ctx, options: &mut ListPathOptions) -> Result<Arc<ErasureObjects>> {
        options.pool = self.get_available_pool_idx(ctx, self.sys().meta(), &options.id, 10 << 20).await as i32;
        if options.pool < 0 {
            // No space or similar, don't persist the listing.
            options.pool = 0;
            options.create = false;
            options.id = String::new();
            options.transient = true;
            return Err(anyhow::Error::new(StorageError::DiskFull));
        }
        let pool = &self.server_pools[options.pool as usize];
        options.set = pool.get_hashed_set_index(&options.id);
        Ok(pool.sets[options.set as usize].clone())
    }

    // Runs the merged listing of all sets in the background and publishes how it ended.
    fn spawn_merged_listing(self: &Arc<Self>, list_ctx: &Ctx, options: ListPathOptions, merged: Sender<MetaCacheEntry>, terminal: Arc<ListingTerminal>) {
        let pools = self.clone();
        let list_ctx = list_ctx.clone();
        tokio::spawn(async move {
            let result = pools.list_merged(&list_ctx, options.clone(), merged).await;
            let error_text = terminal.publish(result, &list_ctx).await;
            options.debugln(&[&"listAndSave: listing", &options.id, &"finished with ", &format!("{error_text:?}")]);
        });
    }
}
