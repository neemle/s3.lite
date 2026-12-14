use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use rand::seq::SliceRandom;
use crate::erasure_server_pool::delete_marker::forward_entry;
use crate::erasure_server_pool::walk_cancel::WalkCancel;

// Fails the walk unless the listing says that it finished: a channel that closes says nothing about that.
struct Unfinished(Option<Arc<WalkCancel>>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(cancel) = self.0.take() {
            cancel.cancel(Some(anyhow!("walk: a set listing ended without finishing")));
        }
    }
}

// SetListing lists one erasure set of a walk into a channel.
pub(super) struct SetListing {
    pub(super) set: Arc<ErasureObjects>,
    pub(super) cancel: Arc<WalkCancel>,
    pub(super) bucket: String,
    pub(super) prefix: String,
    pub(super) options: WalkOptions,
    pub(super) disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) infos: Vec<DiskInfo>,
    pub(super) out: tokio::sync::mpsc::Sender<MetaCacheEntry>,
}

impl SetListing {
pub(super) async fn run(mut self) {
        // defer xioutil.SafeClose(listOut) -- listOut is dropped when the task ends
        // Declared after the parameter, so a task that dies says so before its channel closes.
        let mut unfinished = Unfinished(Some(self.cancel.clone()));
        let send = self.sender();
        let (ask_disks, fallback_disks) = self.choose_disks();

        // However many we ask, versions must exist on ~50%
        let listing_quorum = (ask_disks + 1) / 2;

        let lopts = self.listing_options(listing_quorum, fallback_disks, send);

        if let Err(err) = list_path_raw(&self.cancel.ctx, lopts).await {
            let message = format!("listPathRaw returned {err}: opts(<listPathRawOptions>)");
            // A listing that its cancelled request ended answers that cancellation. Any other failure keeps its own type, as
            // the reference's wrapping does: a missing volume is a missing bucket to the callers.
            self.cancel.cancel(Some(match self.cancel.ctx.err() {
                Some(s3lite_ctx::CtxError::Canceled) => anyhow::Error::from(s3lite_ctx::CtxError::Canceled).context(message),
                _ => err.context(message),
            }));
        }
        unfinished.0 = None;
    }

fn listing_options(&mut self, listing_quorum: i32, fallback_disks: Vec<Option<Arc<dyn StorageAPI>>>, send: Arc<dyn Fn(MetaCacheEntry) -> BoxFuture<'static, ()> + Send + Sync>) -> ListPathRawOptions {
        let mut resolver = self.resolver(listing_quorum);
        let (path, filter_prefix) = self.listing_path();

        let send_agreed = send.clone();
        let set_partial = self.set.clone();
        ListPathRawOptions {
            disks: std::mem::take(&mut self.disks),
            fallback_disks,
            bucket: self.bucket.clone(),
            path,
            filter_prefix,
            recursive: true,
            forward_to: self.options.marker.clone(),
            per_disk_limit: self.options.limit,
            min_disks: listing_quorum,
            report_not_found: false,
            agreed: Some(Box::new(move |entry: MetaCacheEntry| send_agreed(entry))),
            partial: Some(Box::new(move |entries: &mut MetaCacheEntries, errs: &[Option<Error>]| -> BoxFuture<'static, ()> {
                // the sync part runs inside the call, the returned future finishes sending
                let entry = set_partial.resolve_list_entry(entries, errs, &mut resolver);
                let pending = entry.map(|found| send(found));
                Box::pin(async move {
                    futures::future::OptionFuture::from(pending).await;
                })
            })),
            finished: None,
            ..Default::default()
        }
    }

// How to resolve partial results.
    pub(super) fn resolver(&self, listing_quorum: i32) -> MetadataResolutionParams {
        MetadataResolutionParams {
            dir_quorum: listing_quorum,
            obj_quorum: listing_quorum,
            bucket: self.bucket.clone(),
            requested_versions: if self.options.latest_only { 1 } else { 0 },
            ..Default::default()
        }
    }

// The directory to list, and what its entries are filtered by.
    fn listing_path(&self) -> (String, String) {
        let path = base_dir_from_prefix(&self.prefix);
        if path == self.prefix {
            return (path, String::new());
        }
        let filter_prefix = self.prefix.strip_prefix(path.as_str()).unwrap_or(&self.prefix).trim_matches('/').to_string();
        (path, filter_prefix)
    }

// Sends an entry into the channel until the walk ends; directories are ignored.
    fn sender(&self) -> Arc<dyn Fn(MetaCacheEntry) -> BoxFuture<'static, ()> + Send + Sync> {
        let (out, ctx) = (self.out.clone(), self.cancel.ctx.clone());
        Arc::new(move |entry: MetaCacheEntry| {
            let (out, ctx) = (out.clone(), ctx.clone());
            Box::pin(forward_entry(out, ctx, entry))
        })
    }

// Decides how many drives are asked, which of them, and which are kept as a fallback.
    fn choose_disks(&mut self) -> (i32, Vec<Option<Arc<dyn StorageAPI>>>) {
        let set_drive_count = self.set.set_drive_count as i32;
        let mut ask_disks = get_list_quorum(&self.options.ask_disks, set_drive_count);
        if ask_disks == -1 {
            // Of the drives that answered, the ones whose mutation counter is the most common one list; the drives
            // are the online ones of a set that has at least one, and every online drive carries its own info, so
            // the one that reports the common counter, or any of them when no counter has a quorum, is among them
            // and the choice is never empty.
            // If we found disks signature in quorum, we proceed to list
            // from a single drive, shuffling of the drives is subsequently.
            self.disks = get_quorum_disks(&self.disks, &self.infos, self.disks.len().div_ceil(2) as i32);
            ask_disks = 1;
        }

        // Special case: ask all disks if the drive count is 4
        if self.set.set_drive_count == 4 || ask_disks > self.disks.len() as i32 {
            ask_disks = self.disks.len() as i32; // use all available drives
        }

        let mut fallback_disks: Vec<Option<Arc<dyn StorageAPI>>> = Vec::new();
        // Every list quorum is at least one drive and the drives are at least one, so ask_disks is positive here.
        if self.disks.len() > ask_disks as usize {
            self.disks.shuffle(&mut rand::rng());
            fallback_disks = self.disks[ask_disks as usize..].to_vec();
            self.disks.truncate(ask_disks as usize);
        }
        (ask_disks, fallback_disks)
    }
}

#[cfg(test)]
#[path = "set_listing_tests.rs"]
mod set_listing_tests;
