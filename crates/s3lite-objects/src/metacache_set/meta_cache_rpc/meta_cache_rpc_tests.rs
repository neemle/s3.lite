use super::*;
use anyhow::anyhow;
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

/// The peer that owns the listing record, but is not answering.
#[derive(Default)]
struct UnreachableOwner {
    offered: Mutex<Vec<Metacache>>,
}

#[async_trait::async_trait]
impl MetacachePeer for UnreachableOwner {
    async fn update_metacache_listing(&self, _: &Ctx, cache: Metacache) -> Result<Metacache> {
        self.offered.lock().unwrap().push(cache);
        Err(anyhow!("the peer that owns the listing is gone"))
    }

    async fn get_metacache_listing(&self, _: &Ctx, _: ListPathOptions) -> Result<Metacache> {
        Err(anyhow!("the peer that owns the listing is gone"))
    }
}

fn listing_without_owner(owner: Arc<UnreachableOwner>, last_handout: Timestamp) -> (Arc<MetaCacheRPC>, Ctx) {
    let options = ListPathOptions { bucket: "reports".into(), id: "monthly-listing".into(), ..Default::default() };
    let cache = Metacache {
        bucket: options.bucket.clone(), id: options.id.clone(),
        status: SCAN_STATE_STARTED, started: last_handout,
        last_handout, last_update: last_handout, ..Default::default()
    };
    let ctx = Ctx::background().child();
    (Arc::new(MetaCacheRPC::new(options, cache, owner, ctx.clone())), ctx)
}

#[tokio::test]
async fn a_failure_the_owner_cannot_hear_is_still_recorded_on_the_listing() {
    let owner = Arc::new(UnreachableOwner::default());
    let (listing, ctx) = listing_without_owner(owner.clone(), Timestamp::now());

    listing.set_err("a drive went offline mid-listing").await;

    assert_eq!(listing.get_err().await.expect("the listing knows it failed").to_string(), "a drive went offline mid-listing");
    let offered = owner.offered.lock().unwrap().pop().expect("the owner was asked once");
    assert_eq!(offered.status, SCAN_STATE_ERROR);
    assert_eq!(offered.error, "a drive went offline mid-listing");
    assert!(!ctx.to_token().is_cancelled(), "recording a failure does not by itself cancel the listing");
}

#[tokio::test]
async fn a_refresh_the_owner_refuses_neither_ends_the_listing_nor_loses_its_record() {
    let owner = Arc::new(UnreachableOwner::default());
    let (listing, ctx) = listing_without_owner(owner.clone(), Timestamp::now());

    assert!(!listing.push_listing_update().await, "one refused refresh is not the end of a listing");
    assert!(listing.get_err().await.is_none(), "a refused refresh is not a failed listing");
    assert!(!ctx.to_token().is_cancelled());
    let offered = owner.offered.lock().unwrap().pop().expect("the owner was asked once");
    assert_eq!(offered.status, SCAN_STATE_STARTED, "what we hold is still the record the owner was offered");
}

#[tokio::test]
async fn a_finished_listing_is_kept_as_a_success_when_the_owner_cannot_be_reached() {
    let owner = Arc::new(UnreachableOwner::default());
    let (listing, ctx) = listing_without_owner(owner.clone(), Timestamp::now());

    listing.conclude(Ok(())).await.expect("the listing itself succeeded");

    assert!(listing.get_err().await.is_none(), "the set still treats this listing as a success");
    let offered = owner.offered.lock().unwrap().pop().expect("the success was offered to the owner");
    assert_eq!(offered.status, SCAN_STATE_SUCCESS);
    assert!(!ctx.to_token().is_cancelled());
}

#[tokio::test]
async fn a_listing_that_failed_reports_that_failure_even_when_the_owner_cannot_be_reached() {
    let owner = Arc::new(UnreachableOwner::default());
    let (listing, _) = listing_without_owner(owner, Timestamp::now());

    let error = listing.conclude(Err(anyhow!("the walk stopped"))).await.expect_err("the failure of the writer is the result");

    assert_eq!(error.to_string(), "the walk stopped");
    assert_eq!(listing.get_err().await.expect("the failure is recorded").to_string(), "the walk stopped");
}
