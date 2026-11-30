use super::*;
use s3lite_metacache::peer::MetacachePeer;
use s3lite_time::Timestamp;
use std::sync::Mutex;

struct ListingOwner {
    cache: Mutex<Metacache>,
    updated: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl MetacachePeer for ListingOwner {
    async fn update_metacache_listing(&self, _: &Ctx, cache: Metacache) -> Result<Metacache> {
        let mut held = self.cache.lock().unwrap();
        assert_eq!(cache.id, held.id);
        assert_eq!(cache.bucket, held.bucket);
        held.update(cache);
        self.updated.notify_one();
        Ok(held.clone())
    }

    async fn get_metacache_listing(&self, _: &Ctx, _: ListPathOptions) -> Result<Metacache> {
        Ok(self.cache.lock().unwrap().clone())
    }
}

fn listing(last_handout: Timestamp) -> (Arc<MetaCacheRPC>, Arc<ListingOwner>, Ctx) {
    let options = ListPathOptions { bucket: "reports".into(), id: "monthly-listing".into(), ..Default::default() };
    let cache = Metacache {
        bucket: options.bucket.clone(), id: options.id.clone(),
        status: SCAN_STATE_STARTED, started: last_handout,
        last_handout, last_update: last_handout, ..Default::default()
    };
    let owner = Arc::new(ListingOwner { cache: Mutex::new(cache.clone()), updated: tokio::sync::Notify::new() });
    let ctx = Ctx::background().child();
    let listing = Arc::new(MetaCacheRPC::new(options, cache, owner.clone(), ctx.clone()));
    (listing, owner, ctx)
}

#[tokio::test(start_paused = true)]
async fn a_running_listing_refreshes_its_owner_record_until_canceled() {
    let last_handout = Timestamp::now() - Duration::from_secs(30);
    let (listing, owner, ctx) = listing(last_handout);
    listing.spawn_listing_updates(ctx.clone());

    tokio::time::timeout(Duration::from_secs(11), owner.updated.notified()).await.unwrap();
    let updated = owner.cache.lock().unwrap().clone();
    assert!(updated.last_update.is_after(&last_handout));
    assert_eq!(updated.last_handout, last_handout);
    assert_eq!(updated.status, SCAN_STATE_STARTED);
    assert!(!ctx.to_token().is_cancelled());
    ctx.cancel();
}

#[tokio::test]
async fn an_expired_client_stops_the_listing_and_reports_the_owners_error() {
    let stale = Timestamp::now() - METACACHE_MAX_CLIENT_WAIT - Duration::from_secs(60);
    let (listing, owner, ctx) = listing(stale);

    assert!(listing.push_listing_update().await);
    assert!(ctx.to_token().is_cancelled());
    let reason = listing.get_err().await.unwrap().to_string();
    assert_eq!(reason, "client not seen");
    let stored = owner.cache.lock().unwrap();
    assert_eq!(stored.status, SCAN_STATE_ERROR);
    assert_eq!(stored.error, reason);
}
