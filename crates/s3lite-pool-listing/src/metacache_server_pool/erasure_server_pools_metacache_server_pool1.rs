use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::metacache::Metacache;
use futures::future::BoxFuture;
use std::ops::ControlFlow;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsMetacacheServerPool1 {
    // listPath will return the requested entries.
    // If no more entries are in the listing io.EOF is returned,
    // otherwise nil or an unexpected error is returned.
    // The listPathOptions given will be checked and modified internally.
    // Required important fields are Bucket, Prefix, Separator.
    // Other important fields are Limit, Marker.
    // List ID always derived from the Marker.
    // NOTE: Go returns (entries, err) where entries accompany io.EOF; kept as a tuple.
    // TODO(port): receiver is &Arc<Self> because background tasks keep using the pools.
    async fn list_path(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>);
    // Checks the listing request and fills in what the listing needs from it; `Some(error)` ends the listing at once
    // (the error is what the caller gets, an end of stream for the shortcuts).
    async fn settle_list_options(&self, ctx: &Ctx, options: &mut ListPathOptions) -> Option<Error>;
    // Create or ping with handout: asks the peer that owns the listing cache for it. `Some(error)` ends the listing.
    async fn attach_cache(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> Option<Error>;
    // The cache could not be asked for: list on without it.
    fn listing_without_cache(&self, ctx: &Ctx, options: &mut ListPathOptions, err: &Error) -> Option<Error>;
    fn follow_cache(&self, ctx: &Ctx, options: &mut ListPathOptions, cache: Metacache, peer: Option<Arc<PeerRESTClient>>) -> Option<Error>;
    // Streams a listing that has an id: creates it, or resumes the one stored on its set. Break when that answers the
    // listing; Continue (with what has been read) when the listing has to run in place.
    async fn continue_cached_listing(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> ControlFlow<(MetaCacheEntriesSorted, Option<Error>), MetaCacheEntriesSorted>;
    async fn run_cached_listing(self: &Arc<Self>, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>);
    // Do listing in-place.
    // Create output for our results.
    // Create filter for results.
    async fn list_in_place(self: &Arc<Self>, ctx: &Ctx, options: &ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>);
    // The page of a finished in-place listing: cut to the limit, with the id of the listing to continue it.
    fn list_page(options: &ListPathOptions, entries: MetaCacheEntriesSorted, gather_error: Option<Error>) -> (MetaCacheEntriesSorted, Option<Error>);
    // listPathShortcutEOF verifies bucket existence for shortcuts that return
    // without consulting the storage layer. Keep this check out of the normal
    // listing path since GetBucketInfo fans out to peers and disks.
    async fn list_path_shortcut_eof(&self, ctx: &Ctx, bucket: &str) -> Error;
    // listingRLock covers the lock domains used by normal same-key mutations.
    // Multi-pool writes use the pools lock. In a single pool every object write,
    // DELETE and COPY included, locks the object's own set (see NewObjectNSLock),
    // which is the source set here. Releases before that routing locked
    // single-pool DELETE and COPY in the first set, so recovery still takes the
    // first set too, in that order, while nodes of those releases may run. It can
    // drop that lock only behind a version boundary that keeps such nodes out.
    // The returned func is the unlock callback.
    async fn listing_r_lock(&self, ctx: &Ctx, bucket: &str, object: &str, source: &Arc<ErasureObjects>) -> Result<(LockContext, Box<dyn FnOnce() -> BoxFuture<'static, ()> + Send>)>;
    // resolveListingGroup recovers a complete same-name group, never a private
    // per-set contribution. A strictly absent source requires current reads from
    // every pool, since another pool's earlier walk may predate a migration copy.
    async fn resolve_listing_group(&self, ctx: &Ctx, bucket: &str, group: Vec<MetaCacheEntry>) -> Result<Option<MetaCacheEntry>>;
}
