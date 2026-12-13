//! A listing whose cache is refused before its page is answered. The merged listing and the cache writer run in the
//! background, so which of the two the request sees first is up to the scheduler; here the request is held back.
use super::CacheWrites;
use super::flow_walk_entries::{BUCKET, COVER, FIRST_VERSION, file, listing_disk, listing_options, pools_with_disks, walk_bytes};
use crate::metacache_server_pool::ErasureServerPoolsMetacacheServerPool1;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::{ListPathOptions, SCAN_STATE_ERROR};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

/// Polls `listing` so that its page is not answered before `refusal` is there: the request of a busy machine that is not
/// scheduled for a while. A poll before the listing has a cache record only waits for the grace period.
async fn answer_after_the_refusal<F: std::future::Future>(refusal: &dyn Fn() -> Option<String>, listing: F) -> F::Output {
    let mut listing = std::pin::pin!(listing);
    loop {
        if let Poll::Ready(answer) = futures::poll!(listing.as_mut()) {
            return answer;
        }
        let _ = tokio::time::timeout(Duration::from_millis(500), async {
            while refusal().is_none() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await;
    }
}

async fn refused_listing(await_under_the_request_id: bool) {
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
    let bucket_cache = pools.deps.metacache.get_bucket(&ctx, BUCKET).await;
    let refusal = || bucket_cache.clone_caches().into_values().find(|record| record.status == SCAN_STATE_ERROR).map(|record| record.error);

    let (page, error) = answer_after_the_refusal(&refusal, pools.list_path(&ctx, &mut requested)).await;

    if await_under_the_request_id {
        // The wait of `a_drive_refusal_marks_the_listing_cache_failed`, unchanged.
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if bucket_cache.find_cache(requested.clone()).status == SCAN_STATE_ERROR {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
    }
    ctx.cancel();

    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(requested.id.is_empty(), "the listing ran in place and gave up its cache: {}", requested.id);
    assert!(refusal().is_some_and(|error| !error.is_empty()), "the record of the refused cache says why");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cache_refused_before_the_page_is_answered_lets_the_listing_run_in_place() {
    refused_listing(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn detector_the_refusal_is_awaited_under_the_id_of_the_request() {
    refused_listing(true).await;
}
