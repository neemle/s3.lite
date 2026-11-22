use std::sync::Arc;
use std::time::Duration;
use s3lite_service_core::cmd::ErasureObjects;
use anyhow::Error;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::InsufficientReadQuorum;
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_metacache::cmd::ListPathRawOptions;
use s3lite_metacache::cmd::METACACHE_MAX_CLIENT_WAIT;
use s3lite_metacache::cmd::MetaCacheEntries;
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_metacache::cmd::MetacacheBlock;
use s3lite_metacache::cmd::MetadataResolutionParams;
use s3lite_ports::cmd::ObjectOptions;
use anyhow::Result;
use s3lite_metacache::cmd::SCAN_STATE_ERROR;
use s3lite_metacache::cmd::SCAN_STATE_SUCCESS;
use s3lite_types::cmd::StorageError;
use s3lite_types::cmd::UpdateMetadataOpts;
use anyhow::anyhow;
use s3lite_service_core::cmd::bug_log_if;
use s3lite_service_core::cmd::get_list_quorum;
use s3lite_service_core::cmd::get_quorum_disks;
use s3lite_service_core::cmd::internal_log_if;
use s3lite_metacache::cmd::list_path_raw;
use s3lite_metacache::cmd::new_metacache_block_writer;
use s3lite_types::reloc::readers::new_put_obj_reader;
use s3lite_metacache::cmd::Metacache;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::color;
use s3lite_hash::internal::hash;
use futures::future::BoxFuture;
use rand::seq::SliceRandom;
use tokio::sync::mpsc::{Receiver, Sender};

// The drives a set listing asks, in order, and the ones it falls back to when those disagree.
struct ListingDisks {
    disks: Vec<Option<Arc<dyn StorageAPI>>>,
    fallback_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    listing_quorum: i32,
}

// Sends an entry to the listing results unless the listing is canceled first.
fn deliver_entry(results: &Sender<MetaCacheEntry>, ctx: &Ctx, entry: MetaCacheEntry) -> BoxFuture<'static, ()> {
    let results = results.clone();
    let ctx_done = ctx.clone();
    Box::pin(async move {
        tokio::select! {
            _ = ctx_done.cancelled() => {}
            _ = results.send(entry) => {}
        }
    })
}

impl ErasureObjects {
    // resolveListEntry keeps the existing walk resolution and fallback eligibility.
    // Eligible latest-only disagreements are resolved at the pool merger, where a
    // current absence can replace the entire same-name group, including stale walks.
    pub fn resolve_list_entry(self: &Arc<Self>, entries: &mut MetaCacheEntries, errs: &[Option<Error>], resolver: &mut MetadataResolutionParams) -> Option<MetaCacheEntry> {
        let (entry, ok) = entries.resolve(resolver);
        if ok {
            return entry;
        }
        if resolver.requested_versions != 1 {
            return None;
        }
        let valid_indices: Vec<usize> = (0..entries.len()).filter(|&index| entries[index].is_object() && entries[index].xlmeta().is_ok()).collect();
        let first_valid = *valid_indices.first()?;
        let valid = (valid_indices.len() + errs.iter().filter(|err| err.is_some()).count()) as i32;
        if valid < resolver.obj_quorum {
            return None;
        }
        // This entry exists only in the internal set-to-pool stream. Do not retain
        // an arbitrary walk snapshot or encode the pending state as metadata.
        Some(MetaCacheEntry { name: entries[first_valid].name.clone(), listing_set: Some(self.clone()), ..Default::default() })
    }

    // Picks the prioritized non-healing drives a listing asks, and the shuffled-off remainder it falls back to.
    async fn select_listing_disks(&self, ask_disks_setting: &str) -> ListingDisks {
        let (mut disks, infos, _) = self.get_online_disks_with_healing_and_info(true).await;
        let mut ask_disks = get_list_quorum(ask_disks_setting, self.set_drive_count as i32);
        if ask_disks == -1 {
            let quorum_disks = get_quorum_disks(&disks, &infos, (disks.len() as i32 + 1) / 2);
            if quorum_disks.is_empty() {
                // If we did not find suitable disks, perform strict quorum listing
                // as no disk agrees on quorum anymore.
                ask_disks = get_list_quorum("strict", self.set_drive_count as i32);
            } else {
                // If we found disks signature in quorum, we proceed to list
                // from a single drive, shuffling of the drives is subsequently.
                disks = quorum_disks;
                ask_disks = 1;
            }
        }

        // Special case: ask all disks if the drive count is 4
        if self.set_drive_count == 4 || ask_disks > disks.len() as i32 {
            ask_disks = disks.len() as i32; // use all available drives
        }

        // However many we ask, versions must exist on ~50%
        let listing_quorum = (ask_disks + 1) / 2;

        let mut fallback_disks: Vec<Option<Arc<dyn StorageAPI>>> = Vec::new();
        if ask_disks > 0 && disks.len() as i32 > ask_disks {
            disks.shuffle(&mut rand::rng());
            fallback_disks = disks.split_off(ask_disks as usize);
        }
        ListingDisks { disks, fallback_disks, listing_quorum }
    }

    // How to resolve results.
    fn listing_resolver(options: &ListPathOptions, listing_quorum: i32) -> MetadataResolutionParams {
        let mut resolver = MetadataResolutionParams {
            dir_quorum: listing_quorum,
            obj_quorum: listing_quorum,
            bucket: options.bucket.clone(),
            ..Default::default()
        };

        // Maximum versions requested for "latest" object
        // resolution on versioned buckets, this is to be only
        // used when o.Versioned is false
        if !options.versioned {
            resolver.requested_versions = 1;
        }
        resolver
    }

    // How many entries each drive lists at most (0: no limit).
    fn per_disk_limit(options: &ListPathOptions) -> i32 {
        if options.limit > 0 && options.stop_disk_at_limit {
            // Over-read by 4 + 1 for every 16 in limit to give some space for resolver,
            // allow for truncating the list and know if we have more results.
            return options.limit + 4 + (options.limit / 16);
        }
        0
    }

    // Will return io.EOF if continuing would not yield more results.
    // The caller records the terminal error before closing results.
    // TODO(port): results is borrowed (Go chan<-); the caller drops the Sender after recording the error.
    pub async fn list_path(self: &Arc<Self>, ctx: &Ctx, options: ListPathOptions, results: &Sender<MetaCacheEntry>) -> Result<()> {
        options.debugf(&(color::green("listPath:") + " with options: %#v"), &[&options]);

        let ListingDisks { disks, fallback_disks, listing_quorum } = self.select_listing_disks(&options.ask_disks).await;

        let mut resolver = Self::listing_resolver(&options, listing_quorum);
        let per_disk_limit = Self::per_disk_limit(&options);
        let (agreed_results, agreed_ctx) = (results.clone(), ctx.clone());
        let (partial_results, partial_ctx) = (results.clone(), ctx.clone());
        let partial_set = self.clone();
        list_path_raw(ctx, ListPathRawOptions {
            disks,
            fallback_disks,
            bucket: options.bucket.clone(),
            path: options.base_dir.clone(),
            recursive: options.recursive,
            filter_prefix: options.filter_prefix.clone(),
            min_disks: listing_quorum,
            forward_to: options.marker.clone(),
            per_disk_limit,
            agreed: Some(Box::new(move |entry: MetaCacheEntry| -> BoxFuture<'static, ()> {
                deliver_entry(&agreed_results, &agreed_ctx, entry)
            })),
            partial: Some(Box::new(move |entries: &mut MetaCacheEntries, errs: &[Option<Error>]| -> BoxFuture<'static, ()> {
                // Results Disagree :-(
                match partial_set.resolve_list_entry(entries, errs, &mut resolver) {
                    Some(entry) => deliver_entry(&partial_results, &partial_ctx, entry),
                    None => Box::pin(async {}),
                }
            })),
            ..Default::default()
        }).await
    }
}

//msgp:ignore metaCacheRPC
// The listing record of a running listing (the metacache entry kept in step with the peer that owns it).
// TODO(port): Go keeps `mu sync.Mutex` next to `meta *metacache`; here the mutex owns the metacache.
pub struct MetaCacheRPC {
    options: ListPathOptions,
    metacache: tokio::sync::Mutex<Metacache>,
    peer: MetacachePeerRef,
    cancel: Ctx,
}

impl MetaCacheRPC {
    pub fn new(options: ListPathOptions, metacache: Metacache, peer: MetacachePeerRef, cancel: Ctx) -> Self {
        Self { options, metacache: tokio::sync::Mutex::new(metacache), peer, cancel }
    }

    pub async fn set_err(&self, err: &str) {
        let mut guard = self.metacache.lock().await;
        if guard.status == SCAN_STATE_ERROR {
            // An error is already set.
            return;
        }
        let mut metadata = guard.clone();
        metadata.error = err.to_string();
        metadata.status = SCAN_STATE_ERROR;
        if let Ok(updated) = self.options.update_metacache_listing(metadata.clone(), &self.peer).await {
            metadata = updated;
        }
        *guard = metadata;
    }

    // getErr will return an error if the listing failed.
    // The error is not type safe.
    pub async fn get_err(&self) -> Option<Error> {
        let guard = self.metacache.lock().await;
        (guard.status == SCAN_STATE_ERROR).then(|| anyhow!("{}", guard.error))
    }

    // Saves continuous updates until the context is done or the listing is over.
    fn spawn_listing_updates(self: &Arc<Self>, ctx: Ctx) {
        let listing = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(10), Duration::from_secs(10));
            let mut exit = false;
            while !exit {
                tokio::select! {
                    _ = ticker.tick() => {}
                    _ = ctx.cancelled() => {
                        exit = true;
                    }
                }
                exit |= listing.push_listing_update().await;
            }
        });
    }

    // One round of the periodic update; true when the updates have to stop.
    async fn push_listing_update(&self) -> bool {
        let mut guard = self.metacache.lock().await;
        let mut stop = false;
        let first = self.options.update_metacache_listing(guard.clone(), &self.peer).await;
        let updated = match first {
            Ok(meta) if meta.last_handout.elapsed() > METACACHE_MAX_CLIENT_WAIT => {
                stop = true;
                self.expire_listing(meta).await
            }
            other => other,
        };
        if let Ok(meta) = updated {
            if meta.status == SCAN_STATE_ERROR {
                self.cancel.cancel();
                stop = true;
            }
            *guard = meta;
        }
        stop
    }

    // The client has not asked for entries for too long: records the listing as failed and stops it.
    async fn expire_listing(&self, mut meta: Metacache) -> Result<Metacache> {
        self.cancel.cancel();
        meta.status = SCAN_STATE_ERROR;
        meta.error = format!("listing canceled since time since last handout was {}s ago", meta.last_handout.elapsed().as_secs());
        self.options.debugln(&[&(color::green("saveMetaCacheStream: ") + &meta.error)]);
        self.options.update_metacache_listing(meta, &self.peer).await
    }

    // The writer of the blocks has finished with `written`: records a failure, or the success of the whole listing.
    async fn conclude(&self, written: Result<()>) -> Result<()> {
        if let Err(error) = &written {
            self.set_err(&error.to_string()).await;
        }
        let mut guard = self.metacache.lock().await;
        if !guard.error.is_empty() {
            return written;
        }
        // Save success
        guard.status = SCAN_STATE_SUCCESS;
        if let Ok(meta) = self.options.update_metacache_listing(guard.clone(), &self.peer).await {
            *guard = meta;
        }
        Ok(())
    }
}

// Writes the blocks of a listing as objects of the set, and keeps the first block's metadata up to date.
struct BlockSaver {
    set: Arc<ErasureObjects>,
    listing: Arc<MetaCacheRPC>,
    ctx: Ctx,
}

impl BlockSaver {
    const RETRY_DELAY: Duration = Duration::from_millis(200);
    const MAX_TRIES: i32 = 5;

    async fn save_block(&self, block: &mut MetacacheBlock) -> Result<()> {
        let options = &self.listing.options;
        // if the block is 0 bytes and its a first block skip it.
        // skip only this for Transient caches.
        if block.data.is_empty() && block.n == 0 && options.transient {
            return Ok(());
        }
        options.debugln(&[&(color::green("saveMetaCacheStream:") + " saving block"), &block.n, &"to", &options.object_path(block.n)]);
        self.put_block(block).await?;
        if block.n == 0 {
            return Ok(());
        }
        self.update_first_block_metadata(block).await
    }

    async fn put_block(&self, block: &MetacacheBlock) -> Result<()> {
        let size = block.data.len() as i64;
        let reader = hash::new_reader(&self.ctx, Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(block.data.clone())))), hash::Options { size, actual_size: size, ..Default::default() });
        bug_log_if(&self.ctx, reader.as_ref().err(), &[]);
        let mut put_reader = new_put_obj_reader(Arc::new(reader?));
        let object_options = ObjectOptions { user_defined: block.header_kv(), ..Default::default() };
        let put = self.set.put_metacache_object(&self.listing.options.object_path(block.n), &mut put_reader, object_options).await;
        if let Err(err) = put {
            self.listing.set_err(&err.to_string()).await;
            self.listing.cancel.cancel();
            return Err(err);
        }
        Ok(())
    }

    // Update block 0 metadata.
    async fn update_first_block_metadata(&self, block: &MetacacheBlock) -> Result<()> {
        let set = &self.set;
        let mut retries: i32 = 0;
        loop {
            let file_info = FileInfo { metadata: block.header_kv().into_iter().collect(), ..Default::default() };
            let updated = set.update_object_meta_with_opts(ObjectRef::new(set.sys().meta(), &self.listing.options.object_path(0)), &file_info, &set.get_disks(), UpdateMetadataOpts { no_persistence: true, ..Default::default() }).await;
            let Err(err) = updated else {
                return Ok(());
            };
            if s3lite_errkit::find::<_, ObjectNotFound>(&err).is_some() || s3lite_errkit::find::<_, StorageError>(&err).is_some() {
                return Err(err);
            }
            if s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_none() {
                internal_log_if(&self.ctx, Some(&err), &[]);
            }
            if retries >= Self::MAX_TRIES {
                return Err(err);
            }
            retries += 1;
            tokio::time::sleep(Self::RETRY_DELAY).await;
        }
    }
}

impl ErasureObjects {
    pub async fn save_meta_cache_stream(self: &Arc<Self>, ctx: &Ctx, listing: &Arc<MetaCacheRPC>, entries: Receiver<MetaCacheEntry>) -> Result<()> {
        let options = &listing.options;
        options.debugf(&(color::green("saveMetaCacheStream:") + " with options: %#v"), &[options]);

        let result = self.write_cache_blocks(ctx, listing, entries).await;
        // defer cancel()
        listing.cancel.cancel();
        // defer func() { ... }()
        options.debugln(&[&(color::green("saveMetaCacheStream:") + "err:"), &format!("{:?}", result.as_ref().err())]);
        if let Err(error) = &result
            && !s3lite_errkit::is_stream_end(error) {
                let failed_listing = listing.clone();
                let error_text = error.to_string();
                tokio::spawn(async move {
                    failed_listing.set_err(&error_text).await;
                });
                listing.cancel.cancel();
            }
        result
    }

    async fn write_cache_blocks(self: &Arc<Self>, ctx: &Ctx, listing: &Arc<MetaCacheRPC>, entries: Receiver<MetaCacheEntry>) -> Result<()> {
        listing.spawn_listing_updates(ctx.clone());

        // Keep destination...
        // Write results to disk.
        let saver = Arc::new(BlockSaver { set: self.clone(), listing: listing.clone(), ctx: ctx.clone() });
        let mut block_writer = new_metacache_block_writer(entries, Box::new(move |block: &mut MetacacheBlock| -> BoxFuture<'_, Result<()>> {
            let saver = saver.clone();
            Box::pin(async move { saver.save_block(block).await })
        }));

        // Blocks while consuming entries or an error occurs.
        let written = block_writer.close().await;
        listing.conclude(written).await
    }
}
