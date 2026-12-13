//! A listing whose cache is refused before its page is answered. The merged listing and the cache writer run in the
//! background, so which of the two the request sees first is up to the scheduler; here the request is held back.
use super::CacheWrites;
use super::flow_walk_entries::{BUCKET, COVER, FIRST_VERSION, file, listing_disk, listing_options, pools_with_disks, walk_bytes};
use crate::metacache_server_pool::ErasureServerPoolsMetacacheServerPool1;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::{BucketMetacache, ListPathOptions, MetaCacheEntriesSorted, SCAN_STATE_ERROR};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

async fn wait_for_the_refusal(cache: &BucketMetacache) {
    while refusal(cache).is_none() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

fn refusal(cache: &BucketMetacache) -> Option<String> {
    cache.clone_caches().into_values().find(|record| record.status == SCAN_STATE_ERROR).map(|record| record.error)
}

/// Polls `listing` so that its page is not answered before the refusal is recorded: the request of a busy machine that is
/// not scheduled for a while. A poll before the listing has a cache record only waits for the grace period.
async fn answer_after_the_refusal<F: std::future::Future>(cache: &BucketMetacache, listing: F) -> F::Output {
    let mut listing = std::pin::pin!(listing);
    loop {
        if let Poll::Ready(answer) = futures::poll!(listing.as_mut()) {
            return answer;
        }
        let _ = tokio::time::timeout(Duration::from_millis(500), wait_for_the_refusal(cache)).await;
    }
}

struct Answered {
    page: MetaCacheEntriesSorted,
    error: Option<anyhow::Error>,
    requested: ListPathOptions,
    cache: Arc<BucketMetacache>,
}

async fn held_back_listing() -> Answered {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let mut disk = listing_disk(None, Some(walk_bytes(&[entry]).await));
    Arc::get_mut(&mut disk).unwrap().cache_writes = Some(Arc::new(CacheWrites {
        refuse: true,
        ..Default::default()
    }));
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    let mut requested = ListPathOptions {
        marker: ListPathOptions::default().encode_marker(""),
        ..listing_options()
    };
    let cache = pools.deps.metacache.get_bucket(&ctx, BUCKET).await;
    let (page, error) = answer_after_the_refusal(&cache, pools.list_path(&ctx, &mut requested)).await;
    ctx.cancel();
    Answered { page, error, requested, cache }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cache_refused_before_the_page_is_answered_lets_the_listing_run_in_place() {
    let answered = held_back_listing().await;

    assert!(s3lite_errkit::is_stream_end(&answered.error.unwrap()));
    assert_eq!(answered.page.entries().len(), 1);
    assert_eq!(answered.page.entries()[0].name, COVER);
    assert!(answered.requested.id.is_empty(), "the listing ran in place and gave up its cache");
    assert!(refusal(&answered.cache).is_some_and(|error| !error.is_empty()), "the record says why");
}

async fn wait_under_the_request_id(cache: &BucketMetacache, requested: &ListPathOptions) {
    while cache.find_cache(requested.clone()).status != SCAN_STATE_ERROR {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// The wait of `a_drive_refusal_marks_the_listing_cache_failed`, after a page that was held back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn detector_the_refusal_is_awaited_under_the_id_of_the_request() {
    let answered = held_back_listing().await;

    let waited = wait_under_the_request_id(&answered.cache, &answered.requested);

    tokio::time::timeout(Duration::from_secs(3), waited).await.unwrap();
}
