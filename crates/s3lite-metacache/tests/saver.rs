//! The background saver of the manager: it waits for the object layer, cleans the caches of every bucket and purges the
//! trash once a minute, and stops with the process-wide shutdown context. Its own binary because it ends that context.
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::global_context::cancel_global_context;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::cmd::MetacacheManager;
use s3lite_metacache::cmd::metacache::SCAN_STATE_STARTED;
use s3lite_metacache::cmd::metacache_set::metacache_prefix_for_id;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::{DeleteAllSupport, MetacacheHost};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct SaverHost {
    ready: AtomicBool,
    deleted: Mutex<Vec<String>>,
}

#[async_trait]
impl MetacacheHost for SaverHost {
    fn object_layer_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }
    fn delete_all_support(&self) -> DeleteAllSupport {
        DeleteAllSupport::Supported
    }
    async fn delete_all(&self, _ctx: &Ctx, _bucket: &str, prefix: &str) {
        self.deleted.lock().unwrap().push(prefix.to_string());
    }
}

impl SaverHost {
    fn deleted(&self, prefix: &str) -> bool {
        self.deleted.lock().unwrap().iter().any(|deleted| deleted == prefix)
    }
}

fn seconds_ago(seconds: i64) -> s3lite_time::Timestamp {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    s3lite_time::Timestamp::from_secs_nanos(now - seconds, 0)
}

fn running_cache(id: &str, bucket: &str, last_update_seconds_ago: i64) -> Metacache {
    Metacache {
        id: id.to_string(),
        bucket: bucket.to_string(),
        status: SCAN_STATE_STARTED,
        started: seconds_ago(0),
        last_handout: seconds_ago(0),
        last_update: seconds_ago(last_update_seconds_ago),
        ..Default::default()
    }
}

#[tokio::test(start_paused = true)]
async fn the_saver_waits_for_the_object_layer_then_cleans_and_purges_every_minute_until_shutdown() {
    let host = Arc::new(SaverHost::default());
    let manager = MetacacheManager::new(host.clone());
    let context = Ctx::background();

    // the first use of the manager starts the saver; one cache of the bucket has been silent for five minutes
    let bucket = manager.get_bucket(&context, "saver").await;
    bucket.mu.write().caches.insert("silent".to_string(), running_cache("silent", "saver", 5 * 60));
    // a deleted bucket leaves its recently updated cache in the trash
    let doomed = manager.get_bucket(&context, "doomed").await;
    doomed.mu.write().caches.insert("trashed".to_string(), running_cache("trashed", "doomed", 59));
    manager.delete_bucket_cache("doomed").await;
    assert!(manager.update_cache_entry(running_cache("trashed", "doomed", 0)).await.is_ok(), "answered from the trash");

    // without an object layer nothing is cleaned
    tokio::time::sleep(Duration::from_secs(150)).await;
    assert!(!host.deleted(&metacache_prefix_for_id("saver", "silent")));

    // the first minute after the object layer came up passes quietly, the trashed cache ages past a minute
    host.ready.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(!host.deleted(&metacache_prefix_for_id("saver", "silent")), "the first tick comes a minute after the start");
    std::thread::sleep(Duration::from_millis(1500));
    tokio::time::sleep(Duration::from_secs(40)).await;

    assert!(host.deleted(&metacache_prefix_for_id("saver", "silent")), "the silent cache is deleted from the drives");
    assert!(!bucket.mu.read().caches.contains_key("silent"));
    assert!(host.deleted(&metacache_prefix_for_id("doomed", "trashed")), "the trash is purged once its cache is not updated for a minute");
    assert!(manager.update_cache_entry(running_cache("trashed", "doomed", 0)).await.is_err(), "no longer answered from the trash");

    // the shutdown ends the saver: later ticks clean nothing
    cancel_global_context();
    tokio::time::sleep(Duration::from_secs(1)).await;
    bucket.mu.write().caches.insert("late".to_string(), running_cache("late", "saver", 5 * 60));
    tokio::time::sleep(Duration::from_secs(180)).await;
    assert!(!host.deleted(&metacache_prefix_for_id("saver", "late")));
}
