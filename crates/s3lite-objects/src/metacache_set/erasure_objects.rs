use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::prelude::Arc;
use s3lite_ctx::Ctx;
use crate::internal::color;
use futures::future::BoxFuture;
use rand::seq::SliceRandom;
use tokio::sync::mpsc::{Receiver, Sender};
use crate::metacache_set::quorum_common::{deliver_entry, get_list_quorum, get_quorum_disks};
use crate::metacache_set::metadata_part_stream::MetadataPartStream;
use crate::metacache_set::listing_disks::ListingDisks;
use crate::metacache_set::meta_cache_rpc::MetaCacheRPC;
use crate::metacache_set::block_saver::BlockSaver;

impl ErasureObjects {
pub async fn stream_metadata_parts(&self, ctx: &Ctx, options: ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        let mut stream = MetadataPartStream::new(self, ctx, options);
        let error = stream.run().await;
        (stream.entries, error)
    }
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
