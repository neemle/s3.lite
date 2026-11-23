//! The queue statistics and the proxy counters the replication pool reports.
use super::*;
use std::sync::atomic::Ordering;

#[test]
fn the_queue_cache_reports_the_current_maximum_and_average_of_a_bucket_and_of_the_site() {
    let cache = new_queue_cache();
    assert_eq!(cache.get_bucket_stats("bkt").curr.count, 0.0, "an unknown bucket has no queue");
    {
        let mut data = cache.rw_mutex.write();
        let stats = new_in_queue_stats();
        stats.now_bytes.store(300, Ordering::SeqCst);
        stats.now_count.store(3, Ordering::SeqCst);
        data.bucket_stats.insert("bkt".to_string(), stats);
        data.sr_queue_stats.now_bytes.store(500, Ordering::SeqCst);
        data.sr_queue_stats.now_count.store(5, Ordering::SeqCst);
    }
    cache.update();
    {
        let data = cache.rw_mutex.read();
        data.bucket_stats["bkt"].now_count.store(1, Ordering::SeqCst);
        data.bucket_stats["bkt"].now_bytes.store(100, Ordering::SeqCst);
    }
    cache.update();

    let bucket = cache.get_bucket_stats("bkt");
    assert_eq!((bucket.curr.count, bucket.curr.bytes), (1.0, 100.0));
    assert_eq!((bucket.max.count, bucket.max.bytes), (3.0, 300.0));
    assert_eq!((bucket.avg.count, bucket.avg.bytes), (2.0, 200.0));
    let site = cache.get_site_stats();
    assert_eq!((site.curr.count, site.curr.bytes), (5.0, 500.0));
    assert_eq!((site.max.count, site.avg.count), (5.0, 5.0));
}

#[test]
fn proxied_calls_are_counted_per_bucket_and_for_the_site_and_other_calls_are_not() {
    let cache = new_proxy_stats_cache();
    assert_eq!(cache.get_bucket_stats("bkt").head_total, 0);
    for (api, failed) in [
        (PUT_OBJECT_TAGGING_API, false),
        (GET_OBJECT_TAGGING_API, false),
        (REMOVE_OBJECT_TAGGING_API, true),
        (HEAD_OBJECT_API, false),
        (HEAD_OBJECT_API, true),
        (GET_OBJECT_API, true),
        ("ListObjects", false),
    ] {
        cache.inc("bkt", api, failed);
    }
    cache.inc("other", GET_OBJECT_API, false);

    let bucket = cache.get_bucket_stats("bkt");
    assert_eq!((bucket.put_tag_total, bucket.get_tag_total, bucket.rmv_tag_total, bucket.head_total, bucket.get_total), (1, 1, 0, 1, 0));
    assert_eq!((bucket.put_tag_failed_total, bucket.get_tag_failed_total, bucket.rmv_tag_failed_total, bucket.head_failed_total, bucket.get_failed_total), (0, 0, 1, 1, 1));
    let site = cache.get_site_stats();
    assert_eq!((site.get_total, site.get_failed_total, site.head_total), (1, 1, 1), "the site adds the buckets up; a call of another kind is not counted");
    assert_eq!(cache.get_bucket_stats("ListObjects"), ProxyMetric::default());
}
