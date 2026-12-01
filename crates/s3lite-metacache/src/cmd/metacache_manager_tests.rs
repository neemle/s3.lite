use super::*;
use crate::{DefaultMetacacheHost, DeleteAllSupport};
use crate::cmd::metacache_prefix_for_id;
use s3lite_time::Timestamp;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

fn request(bucket: &str, id: &str) -> ListPathOptions {
    ListPathOptions { bucket: bucket.into(), id: id.into(), base_dir: "monthly/".into(), recursive: true, ..Default::default() }
}

fn old_update() -> Timestamp {
    Timestamp::now() - Duration::from_mins(2)
}

#[derive(Default)]
struct TestHost {
    ready: AtomicBool,
    debug: bool,
    deleted: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl MetacacheHost for TestHost {
    fn object_layer_ready(&self) -> bool { self.ready.load(Ordering::Relaxed) }
    fn debug_log(&self) -> bool { self.debug }
    fn delete_all_support(&self) -> DeleteAllSupport { DeleteAllSupport::Supported }

    async fn delete_all(&self, _context: &Ctx, _volume: &str, prefix: &str) {
        self.deleted.lock().unwrap().push(prefix.into());
    }
}

#[tokio::test(start_paused = true)]
async fn a_bucket_lookup_starts_the_supervised_saver() {
    let host = Arc::new(TestHost { ready: AtomicBool::new(true), ..Default::default() });
    let manager = MetacacheManager::new(host.clone());
    let bucket = manager.get_bucket(&Ctx::background(), "archives").await;
    let mut requested = request("archives", "expired");
    requested.create = true;
    bucket.find_cache(requested);
    bucket.mu.write().caches.get_mut("expired").unwrap().last_update = old_update();
    tokio::time::sleep(Duration::from_secs(65)).await;
    assert!(host.deleted.lock().unwrap().contains(&metacache_prefix_for_id("archives", "expired")));
}

#[tokio::test]
async fn deleting_all_can_be_the_first_operation_on_a_manager() {
    let manager = MetacacheManager::new(Arc::new(DefaultMetacacheHost));
    assert!(!manager.init.is_completed());
    manager.delete_all().await;
    assert!(manager.init.is_completed());
    assert!(manager.mu.read().await.buckets.is_empty());
}

#[tokio::test]
async fn bucket_cleanup_removes_mismatched_records_and_preserves_a_live_local_record() {
    let host = Arc::new(TestHost { debug: true, ..Default::default() });
    let bucket = new_bucket_metacache("archives", false, host.clone()).await;
    let mut local = request("archives", "local");
    local.create = true;
    bucket.find_cache(local);
    let foreign = request("old-archive", "foreign").new_metacache();
    let wrong_id = request("archives", "reused-id").new_metacache();
    {
        let mut index = bucket.mu.write();
        index.caches.insert(foreign.id.clone(), foreign);
        index.caches.insert("wrong-id".into(), wrong_id);
    }
    bucket.cleanup().await;
    assert_eq!(bucket.clone_caches().keys().next().unwrap(), "local");
    assert_eq!(bucket.clone_caches().len(), 1);
    let deleted = host.deleted.lock().unwrap();
    assert!(deleted.contains(&metacache_prefix_for_id("old-archive", "foreign")));
    assert!(deleted.contains(&metacache_prefix_for_id("archives", "reused-id")));
    drop(deleted);

    let fallback = new_bucket_metacache("archives", false, Arc::new(DefaultMetacacheHost)).await;
    let mut local = request("archives", "retained");
    local.create = true;
    fallback.find_cache(local);
    fallback.delete_all().await;
    assert!(fallback.clone_caches().contains_key("retained"));
}

#[tokio::test]
async fn the_local_peer_creates_and_returns_only_the_requested_listing() {
    let host: Arc<dyn MetacacheHost> = Arc::new(DefaultMetacacheHost);
    let manager = MetacacheManager::new(host.clone());
    assert!(Arc::ptr_eq(&manager.host(), &host));
    let peer = manager.local_peer();
    let context = Ctx::background();
    let mut requested = request("archives", "r1");
    let error = peer.update_metacache_listing(&context, requested.new_metacache()).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound));

    let missing = peer.get_metacache_listing(&context, requested.clone()).await.unwrap();
    assert_eq!((missing.id.as_str(), missing.status), ("r1", SCAN_STATE_NONE));
    let error = peer.update_metacache_listing(&context, requested.new_metacache()).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
    requested.create = true;
    let found = peer.get_metacache_listing(&context, requested.clone()).await.unwrap();
    assert_eq!((found.status, found.root.as_str()), (SCAN_STATE_STARTED, "monthly/"));
    assert_eq!(found.data_version, crate::cmd::METACACHE_STREAM_VERSION);
    let before = found.last_handout;
    let existing = peer.get_metacache_listing(&context, requested).await.unwrap();
    assert!(!existing.last_handout.is_before(before));

    let mut completed = found;
    completed.status = SCAN_STATE_SUCCESS;
    let stored = peer.update_metacache_listing(&context, completed).await.unwrap();
    assert_eq!(stored.status, SCAN_STATE_SUCCESS);
    assert!(stored.finished());
}

#[tokio::test]
async fn removing_a_bucket_keeps_recent_clients_informed_and_removes_old_storage() {
    let host = Arc::new(TestHost::default());
    let manager = MetacacheManager::new(host.clone());
    let context = Ctx::background();
    manager.delete_bucket_cache("unknown").await;
    let bucket = manager.get_bucket(&context, "archives").await;
    assert!(Arc::ptr_eq(&bucket, &manager.get_bucket(&context, "archives").await));
    for id in ["recent", "stale"] {
        let mut listing = request("archives", id);
        listing.create = true;
        bucket.find_cache(listing);
    }
    bucket.mu.write().caches.get_mut("stale").unwrap().last_update = old_update();
    manager.delete_bucket_cache("archives").await;
    assert!(host.deleted.lock().unwrap().contains(&metacache_prefix_for_id("archives", "stale")));
    let mut listed = request("archives", "recent").new_metacache();
    listed.status = SCAN_STATE_SUCCESS;
    let answer = manager.update_cache_entry(listed.clone()).await.unwrap();
    assert_eq!((answer.status, answer.error.as_str()), (SCAN_STATE_ERROR, "Bucket deleted"));
    manager.purge_trash().await;
    assert!(manager.mu.read().await.trash.contains_key("recent"));
    manager.mu.write().await.trash.get_mut("recent").unwrap().last_update = old_update();
    manager.purge_trash().await;
    assert!(!manager.mu.read().await.trash.contains_key("recent"));
    assert!(host.deleted.lock().unwrap().contains(&metacache_prefix_for_id("archives", "recent")));
    assert!(manager.update_cache_entry(listed).await.is_err());

    let restored = manager.get_bucket(&context, "archives").await;
    assert!(!Arc::ptr_eq(&bucket, &restored));
    manager.bucket_slot("initializing").await;
    manager.delete_all().await;
    assert!(manager.mu.read().await.buckets.is_empty());
    assert_eq!(host.deleted.lock().unwrap().last().unwrap(), &metacache_prefix_for_id("archives", "/"));
}

struct PollPeer {
    response: Option<Metacache>,
    reported: Mutex<Vec<Metacache>>,
}

#[async_trait::async_trait]
impl MetacachePeer for PollPeer {
    async fn update_metacache_listing(&self, _ctx: &Ctx, cache: Metacache) -> Result<Metacache> {
        self.reported.lock().unwrap().push(cache.clone());
        Ok(cache)
    }

    async fn get_metacache_listing(&self, _ctx: &Ctx, options: ListPathOptions) -> Result<Metacache> {
        assert_eq!(options.id, "listing");
        assert!(!options.create);
        self.response.clone().ok_or_else(|| anyhow!("peer unavailable"))
    }
}

#[tokio::test]
async fn a_failed_block_read_polls_its_existing_cache_and_expires_a_stalled_scan() {
    let mut listing = request("archives", "listing");
    listing.create = true;
    let context = Ctx::background();
    for (state, vanished, failure, expired, expected) in [
        (SCAN_STATE_NONE, false, "", false, "missing"),
        (SCAN_STATE_STARTED, true, "", false, "missing"),
        (SCAN_STATE_STARTED, false, "", false, "running"),
        (SCAN_STATE_SUCCESS, false, "", false, "done"),
        (SCAN_STATE_STARTED, false, "", true, "timeout: list listing not updated"),
        (SCAN_STATE_ERROR, false, "", false, "running"),
        (SCAN_STATE_ERROR, false, "disconnected drive", false, "async cache listing failed with: disconnected drive"),
    ] {
        let cache = Metacache {
            id: listing.id.clone(), status: state, file_not_found: vanished, error: failure.into(),
            last_update: if expired { old_update() } else { Timestamp::now() },
            ..Default::default()
        };
        let owner = Arc::new(PollPeer { response: Some(cache), reported: Mutex::new(Vec::new()) });
        let peer: MetacachePeerRef = owner.clone();
        let result = listing.check_metacache_state(&context, &peer).await;
        match expected {
            "missing" => assert!(s3lite_errkit::has(&result.unwrap_err(), &StorageError::FileNotFound)),
            "running" => assert!(!result.unwrap()),
            "done" => assert!(result.unwrap()),
            expected => assert_eq!(result.unwrap_err().to_string(), expected),
        }
        let reported = owner.reported.lock().unwrap();
        assert_eq!(reported.len(), usize::from(expired));
        if let Some(report) = reported.first() {
            assert_eq!(report.status, SCAN_STATE_ERROR);
            assert_eq!(report.error, expected);
        }
    }
    let absent: MetacachePeerRef = Arc::new(PollPeer { response: None, reported: Mutex::new(Vec::new()) });
    assert_eq!(listing.check_metacache_state(&context, &absent).await.unwrap_err().to_string(), "peer unavailable");
}

#[tokio::test(start_paused = true)]
async fn the_saver_waits_for_storage_then_cleans_indexes_and_purges_on_shutdown() {
    let host = Arc::new(TestHost::default());
    let manager = MetacacheManager::new(host.clone());
    manager.init.call_once(|| {});
    let context = Ctx::background();
    let bucket = manager.get_bucket(&context, "archives").await;
    let mut requested = request("archives", "unreported");
    requested.create = true;
    bucket.find_cache(requested);
    bucket.mu.write().caches.get_mut("unreported").unwrap().last_update = old_update();
    manager.bucket_slot("initializing").await;

    let saver = manager.spawn_saver(&context);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(bucket.mu.read().caches.contains_key("unreported"));
    host.ready.store(true, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_secs(65)).await;
    assert!(!bucket.mu.read().caches.contains_key("unreported"));
    assert!(host.deleted.lock().unwrap().contains(&metacache_prefix_for_id("archives", "unreported")));

    let mut trashed = request("archives", "removed").new_metacache();
    trashed.last_update = old_update();
    manager.mu.write().await.trash.insert(trashed.id.clone(), trashed);
    context.cancel();
    tokio::time::timeout(Duration::from_secs(1), saver).await.unwrap().unwrap();
    assert!(manager.mu.read().await.trash.is_empty());
    assert!(host.deleted.lock().unwrap().contains(&metacache_prefix_for_id("archives", "removed")));
}

#[tokio::test]
async fn an_overfull_bucket_evicts_eligible_idle_caches_and_keeps_active_listings() {
    let host = Arc::new(TestHost::default());
    let bucket = new_bucket_metacache("archives", false, host.clone()).await;
    let now = Timestamp::now();
    let other = bucket.find_cache(request("another-bucket", "foreign"));
    assert_eq!(other.status, SCAN_STATE_NONE);
    assert!(other.id.is_empty());
    for id in 0..METACACHE_MAX_ENTRIES {
        let mut listing = request("archives", &format!("complete-{id}"));
        listing.create = true;
        let mut cache = bucket.find_cache(listing);
        cache.status = SCAN_STATE_SUCCESS;
        bucket.update_cache_entry(cache).ok().unwrap();
        bucket.mu.write().caches.get_mut(&format!("complete-{id}")).unwrap().last_handout = now - Duration::from_mins(10);
    }
    for id in ["still-active", "no-longer-active"] {
        let mut listing = request("archives", id);
        listing.create = true;
        let mut cache = bucket.find_cache(listing);
        cache.status = SCAN_STATE_SUCCESS;
        bucket.update_cache_entry(cache).ok().unwrap();
    }
    bucket.mu.write().caches.get_mut("no-longer-active").unwrap().last_handout = now - Duration::from_mins(4);
    bucket.cleanup().await;
    let remaining = bucket.clone_caches();
    assert!(remaining.contains_key("still-active"));
    assert!(!remaining.contains_key("no-longer-active"));
    assert_eq!(remaining.len(), METACACHE_MAX_ENTRIES + 1);
    assert_eq!(*host.deleted.lock().unwrap(), [metacache_prefix_for_id("archives", "no-longer-active")]);
    assert!(!bucket.mu.read().caches_root["monthly/"].iter().any(|id| id == "no-longer-active"));
    bucket.delete_cache("no-longer-active").await;
    assert_eq!(host.deleted.lock().unwrap().len(), 1);
}
