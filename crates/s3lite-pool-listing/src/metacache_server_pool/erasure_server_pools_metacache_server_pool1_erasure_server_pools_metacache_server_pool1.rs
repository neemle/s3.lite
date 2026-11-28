use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use crate::metacache::Metacache;
use crate::internal::grid;
use futures::future::BoxFuture;
use std::ops::ControlFlow;
use crate::metacache_server_pool::erasure_server_pools_metacache_server_pool1::ErasureServerPoolsMetacacheServerPool1;
use crate::metacache_server_pool::mark_cache::mark_cache_unused;

impl ErasureServerPoolsMetacacheServerPool1 for ErasureServerPools {
    // listPath will return the requested entries.
    // If no more entries are in the listing io.EOF is returned,
    // otherwise nil or an unexpected error is returned.
    // The listPathOptions given will be checked and modified internally.
    // Required important fields are Bucket, Prefix, Separator.
    // Other important fields are Limit, Marker.
    // List ID always derived from the Marker.
    // NOTE: Go returns (entries, err) where entries accompany io.EOF; kept as a tuple.
    // TODO(port): receiver is &Arc<Self> because background tasks keep using the pools.
    async fn list_path(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        let mut entries = MetaCacheEntriesSorted::default();
        if let Some(early_end) = self.settle_list_options(ctx, options).await {
            return (entries, Some(early_end));
        }

        // We have 2 cases:
        // 1) Cold listing, just list.
        // 2) Returning, but with no id. Start async listing.
        // 3) Returning, with ID, stream from list.
        //
        // If we don't have a list id we must ask the server if it has a cache or create a new.
        if !options.id.is_empty() && !options.transient
            && let Some(early_end) = self.attach_cache(ctx, options).await {
                return (entries, Some(early_end));
            }

        if !options.id.is_empty() && !options.transient {
            // We have an existing list ID, continue streaming.
            match self.continue_cached_listing(ctx, options).await {
                ControlFlow::Break(done) => return done,
                ControlFlow::Continue(partial) => entries = partial,
            }
        }

        if context_canceled(ctx) {
            return (entries, ctx.err().map(Into::into));
        }
        self.list_in_place(ctx, options).await
    }

    // Checks the listing request and fills in what the listing needs from it; `Some(error)` ends the listing at once
    // (the error is what the caller gets, an end of stream for the shortcuts).
    async fn settle_list_options(&self, ctx: &Ctx, options: &mut ListPathOptions) -> Option<Error> {
        if let Err(err) = check_list_objs_args(ctx, self.sys(), &options.bucket, &options.prefix, &options.marker) {
            return Some(err);
        }

        // Marker points to before the prefix, just ignore it.
        if options.marker < options.prefix {
            options.marker = String::new();
        }

        // Marker not common with prefix is not implemented. Send an empty response.
        // With max keys of zero we have reached eof, return right here.
        // For delimiter and prefix as '/' we do not list anything at all
        // along // with the prefix. On a flat namespace with 'prefix'
        // as '/' we don't have any entries, since all the keys are
        // of form 'keyName/...'
        let marker_outside_prefix = !options.marker.is_empty() && !options.prefix.is_empty() && !has_prefix(&options.marker, &options.prefix);
        if marker_outside_prefix || options.limit == 0 || options.prefix.starts_with(SLASH_SEPARATOR) {
            return Some(self.list_path_shortcut_eof(ctx, &options.bucket).await);
        }

        // If delimiter is slashSeparator we must return directories of
        // the non-recursive scan unless explicitly requested.
        options.include_directories = options.separator == SLASH_PATH_SEPARATOR;
        if (options.separator == SLASH_PATH_SEPARATOR || options.separator.is_empty()) && !options.recursive {
            options.recursive = options.separator != SLASH_PATH_SEPARATOR;
            options.separator = SLASH_PATH_SEPARATOR.to_string();
        } else {
            // Default is recursive, if delimiter is set then list non recursive.
            options.recursive = true;
        }

        // Decode and get the optional list id from the marker.
        options.parse_marker();
        if options.base_dir.is_empty() {
            options.base_dir = base_dir_from_prefix(&options.prefix);
        }
        options.transient = options.transient || is_reserved_or_invalid_bucket(&options.bucket, false, self.sys());
        options.set_filter();
        if options.transient {
            options.create = false;
        }
        None
    }

    // Create or ping with handout: asks the peer that owns the listing cache for it. `Some(error)` ends the listing.
    async fn attach_cache(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> Option<Error> {
        let peer = self.deps.notify.notification_sys.rest_client_from_hash(&path_join(&[&options.bucket, &options.prefix]));
        let found = match &peer {
            None => Ok(self.deps.metacache.get_bucket(ctx, &options.bucket).await.find_cache(options.clone())),
            Some(client) => {
                let peer_ctx = ctx.with_timeout(Duration::from_secs(5));
                let found = PeerRESTClient::get_metacache_listing(client.as_ref(), &peer_ctx, options.clone()).await;
                peer_ctx.cancel();
                found
            }
        };
        match found {
            Err(err) => self.listing_without_cache(ctx, options, &err),
            Ok(cache) => self.follow_cache(ctx, options, cache, peer),
        }
    }

    // The cache could not be asked for: list on without it.
    fn listing_without_cache(&self, ctx: &Ctx, options: &mut ListPathOptions, err: &Error) -> Option<Error> {
        if s3lite_ctx::is_canceled(err) {
            // Context is canceled, return at once.
            // request canceled, no entries to return
            return Some(anyhow::Error::new(s3lite_errkit::StreamEnd));
        }
        if !(s3lite_ctx::is_deadline_exceeded(err) || is_err(err, &[&*grid::ERR_DISCONNECTED])) {
            // Report error once per bucket, but continue listing.x
            storage_log_once_if(ctx, Some(err), &format!("GetMetacacheListing:{}", options.bucket), &[]);
        }
        options.transient = true;
        options.create = false;
        options.id = must_get_uuid();
        None
    }

    fn follow_cache(&self, ctx: &Ctx, options: &mut ListPathOptions, cache: Metacache, peer: Option<Arc<PeerRESTClient>>) -> Option<Error> {
        if cache.file_not_found {
            // No cache found, no entries found.
            return Some(anyhow::Error::new(s3lite_errkit::StreamEnd));
        }
        if cache.status == SCAN_STATE_ERROR || cache.status == SCAN_STATE_NONE {
            options.id = String::new();
            options.create = false;
            options.debugln(&[&"scan status", &cache.status, &" - waiting a roundtrip to create"]);
            return None;
        }
        // Continue listing
        options.id = cache.id.clone();
        let keep_alive_ctx = ctx.clone();
        let keep_alive_peer = metacache_peer(peer, &self.deps.metacache);
        let host = self.deps.metacache.host();
        tokio::spawn(async move {
            cache.keep_alive(&keep_alive_ctx, keep_alive_peer, host).await;
        });
        None
    }

    // Streams a listing that has an id: creates it, or resumes the one stored on its set. Break when that answers the
    // listing; Continue (with what has been read) when the listing has to run in place.
    async fn continue_cached_listing(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> ControlFlow<(MetaCacheEntriesSorted, Option<Error>), MetaCacheEntriesSorted> {
        let (mut entries, listing_error) = self.run_cached_listing(ctx, options).await;
        let expected = listing_error.as_ref().is_none_or(|error| {
            s3lite_ctx::is_canceled(error) || s3lite_ctx::is_deadline_exceeded(error) || s3lite_errkit::is_stream_end(error)
        });
        if expected {
            // Expected good errors we don't need to return error.
            return ControlFlow::Break((entries, listing_error));
        }
        entries.truncate(0);
        let peer = self.deps.notify.notification_sys.rest_client_from_hash(&path_join(&[&options.bucket, &options.prefix]));
        if let Some(peer) = peer {
            tokio::spawn(mark_cache_unused(Arc::new(MetacachePeerClient(peer)), options.clone()));
        }
        options.id = String::new();
        ControlFlow::Continue(entries)
    }

    async fn run_cached_listing(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        if options.create {
            options.debugln(&[&"Creating", &*options]);
            let (mut entries, listing_error) = self.list_and_save(ctx, options).await;
            if listing_error.as_ref().is_some_and(|error| !s3lite_errkit::is_stream_end(error)) {
                entries.truncate(0);
            }
            return (entries, listing_error);
        }
        let (pool, set) = (options.pool as usize, options.set as usize);
        if pool < self.server_pools.len() && set < self.server_pools[pool].sets.len() {
            options.debugln(&[&"Resuming", &*options]);
            let (mut entries, listing_error) = self.server_pools[pool].sets[set].stream_metadata_parts(ctx, options.clone()).await;
            entries.reuse = true; // We read from stream and are not sharing results.
            return (entries, listing_error);
        }
        options.pool = 0;
        options.set = 0;
        (MetaCacheEntriesSorted::default(), Some(anyhow!("invalid pool/set")))
    }

    // Do listing in-place.
    // Create output for our results.
    // Create filter for results.
    async fn list_in_place(self: &Arc<Self>, ctx: &Ctx, options: &ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        options.debugln(&[&"Raw List", &*options]);
        let (filter_tx, filter_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(options.limit as usize);
        let list_ctx = ctx.child();
        let filtered_results = options.gather_results(&list_ctx, filter_rx);

        let mut merge_options = options.clone();
        let list_fut = async {
            if merge_options.lifecycle.is_none() {
                // No filtering ahead, ask drives to stop
                // listing exactly at a specific limit.
                merge_options.stop_disk_at_limit = true;
            }
            let list_result = self.list_merged(&list_ctx, merge_options.clone(), filter_tx).await;
            merge_options.debugln(&[&"listMerged returned with", &format!("{:?}", list_result.as_ref().err())]);
            list_result
        };
        let gather_fut = async {
            let gathered = filtered_results().await;
            list_ctx.cancel();
            gathered
        };
        let (list_result, (gathered, gather_error)) = tokio::join!(list_fut, gather_fut);
        if let Err(list_error) = list_result
            && !s3lite_ctx::is_canceled(&list_error) {
                return (gathered, Some(list_error));
            }
        Self::list_page(options, gathered, gather_error)
    }

    // The page of a finished in-place listing: cut to the limit, with the id of the listing to continue it.
    fn list_page(options: &ListPathOptions, mut entries: MetaCacheEntriesSorted, gather_error: Option<Error>) -> (MetaCacheEntriesSorted, Option<Error>) {
        entries.reuse = true;
        let truncated = entries.len() as i64 > options.limit as i64 || gather_error.is_none();
        entries.truncate(options.limit as usize);
        if !options.transient && truncated {
            entries.list_id = if options.id.is_empty() { must_get_uuid() } else { options.id.clone() };
        }
        if !truncated {
            return (entries, Some(anyhow::Error::new(s3lite_errkit::StreamEnd)));
        }
        (entries, None)
    }

    // listPathShortcutEOF verifies bucket existence for shortcuts that return
    // without consulting the storage layer. Keep this check out of the normal
    // listing path since GetBucketInfo fans out to peers and disks.
    async fn list_path_shortcut_eof(&self, ctx: &Ctx, bucket: &str) -> Error {
        if let Err(err) = self.get_bucket_info(ctx, bucket, BucketOptions::default()).await {
            return err;
        }
        anyhow::Error::new(s3lite_errkit::StreamEnd)
    }

    // listingRLock covers the lock domains used by normal same-key mutations.
    // Multi-pool writes use the pools lock. In a single pool every object write,
    // DELETE and COPY included, locks the object's own set (see NewObjectNSLock),
    // which is the source set here. Releases before that routing locked
    // single-pool DELETE and COPY in the first set, so recovery still takes the
    // first set too, in that order, while nodes of those releases may run. It can
    // drop that lock only behind a version boundary that keeps such nodes out.
    // The returned func is the unlock callback.
    async fn listing_r_lock(&self, ctx: &Ctx, bucket: &str, object: &str, source: &Arc<ErasureObjects>) -> Result<(LockContext, Box<dyn FnOnce() -> BoxFuture<'static, ()> + Send>)> {
        let first_set = self.server_pools[0].sets[0].clone();
        let first = self.new_ns_lock(bucket, object);
        let first_ctx = first.get_r_lock(ctx, &self.deps.listing_operation_timeout).await?;
        // The sets of one local pool share the same namespace lock map.
        if !self.single_pool() || Arc::ptr_eq(source, &first_set) || !source.ns_mutex.is_dist_erasure {
            let first_release = first_ctx.clone();
            return Ok((first_ctx, Box::new(move || Box::pin(async move { first.r_unlock(first_release) }))));
        }
        // Shared nsMutex pointers do not prove shared distributed locker sets.
        let second = source.new_ns_lock(bucket, object);
        let second_ctx = match second.get_r_lock(&first_ctx.context(), &self.deps.listing_operation_timeout).await {
            Ok(locked) => locked,
            Err(error) => {
                first.r_unlock(first_ctx);
                return Err(error);
            }
        };
        let second_release = second_ctx.clone();
        Ok((second_ctx, Box::new(move || Box::pin(async move {
            second.r_unlock(second_release);
            first.r_unlock(first_ctx);
        }))))
    }

    // resolveListingGroup recovers a complete same-name group, never a private
    // per-set contribution. A strictly absent source requires current reads from
    // every pool, since another pool's earlier walk may predate a migration copy.
    async fn resolve_listing_group(&self, ctx: &Ctx, bucket: &str, mut group: Vec<MetaCacheEntry>) -> Result<Option<MetaCacheEntry>> {
        let result = self.resolve_listing_group_inner(ctx, bucket, &mut group).await;
        // Recovery consumes this group. Return reusable walk buffers only after
        // their contents have been copied into the newly encoded result.
        for entry in group.iter_mut().filter(|entry| entry.reusable) {
            meta_data_pool_put(std::mem::take(&mut entry.metadata));
        }
        result
    }
}
