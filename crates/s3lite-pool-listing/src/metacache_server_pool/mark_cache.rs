use crate::prelude::*;
use crate::*;

// Tells the peer that a listing cache is no longer used: it is marked as failed there.
pub(super) async fn mark_cache_unused(peer: Arc<PeerRESTClient>, options: ListPathOptions) {
    let ctx = GLOBAL_CONTEXT.with_timeout(Duration::from_secs(5));
    if let Ok(mut cache) = PeerRESTClient::get_metacache_listing(peer.as_ref(), &ctx, options).await {
        cache.error = "no longer used".to_string();
        cache.status = SCAN_STATE_ERROR;
        let _ = PeerRESTClient::update_metacache_listing(peer.as_ref(), &ctx, cache).await;
    }
    ctx.cancel();
}

// listingSetOf recovers the erasure set a walk entry came from: the listing cache keeps it as an opaque handle.
pub fn listing_set_of(listing_set: &ListingSet) -> Option<Arc<ErasureObjects>> {
    listing_set.clone().downcast::<ErasureObjects>().ok()
}

pub(super) fn entry_set(entry: &MetaCacheEntry) -> Option<Arc<ErasureObjects>> {
    entry.listing_set.as_ref().and_then(listing_set_of)
}

// The listing lock is only good while the context it was taken under is alive.
pub(super) fn ensure_lock_alive(lock: &LockContext) -> Result<()> {
    lock.context().err().map_or(Ok(()), |err| Err(err.into()))
}
