use super::*;
use crate::{DefaultMetacacheHost, DeleteAllSupport, MetacacheHost, MetacachePeer};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn expired_by(minutes: u64) -> Timestamp {
    Timestamp::now() - Duration::from_mins(minutes)
}

#[test]
fn completed_cache_and_running_cache_have_distinct_idle_lifetimes() {
    let mut cache = Metacache { status: SCAN_STATE_STARTED, last_update: Timestamp::now(), ..Default::default() };
    assert!(!cache.finished());
    assert!(cache.worth_keeping());
    cache.last_update = expired_by(2);
    assert!(!cache.worth_keeping());

    cache.ended = cache.last_update;
    cache.status = SCAN_STATE_SUCCESS;
    cache.last_handout = expired_by(10);
    assert!(cache.finished());
    assert!(cache.worth_keeping());
    cache.last_handout = expired_by(16);
    assert!(!cache.worth_keeping());
}

#[test]
fn scan_reports_preserve_the_first_failure_and_mark_expired_clients() {
    let mut cache = Metacache { status: SCAN_STATE_STARTED, last_handout: expired_by(4), ..Default::default() };
    cache.update(Metacache { status: SCAN_STATE_STARTED, ..Default::default() });
    assert_eq!(cache.status, SCAN_STATE_ERROR);
    assert_eq!(cache.error, "client not seen");
    assert!(!cache.last_update.is_zero());
    cache.update(Metacache { error: "retry disconnected".into(), file_not_found: true, status: SCAN_STATE_ERROR, ..Default::default() });
    assert_eq!(cache.error, "client not seen");
    cache.update(Metacache { status: SCAN_STATE_SUCCESS, ..Default::default() });
    assert!(cache.file_not_found);

    let mut finished = Metacache { status: SCAN_STATE_STARTED, last_handout: Timestamp::now(), ..Default::default() };
    finished.update(Metacache { status: SCAN_STATE_SUCCESS, ..Default::default() });
    assert!(finished.finished());
    assert_eq!(finished.status, SCAN_STATE_SUCCESS);

    let mut failed = Metacache { status: SCAN_STATE_STARTED, last_handout: Timestamp::now(), ..Default::default() };
    failed.update(Metacache { error: "walk interrupted".into(), status: SCAN_STATE_ERROR, ..Default::default() });
    assert!(failed.finished());
    assert_eq!(failed.error, "walk interrupted");
}

#[test]
fn current_behavior_pending_dos_185_a_stale_update_can_expire_a_live_handout() {
    let mut owner = Metacache { status: SCAN_STATE_STARTED, last_handout: expired_by(2), ..Default::default() };
    let stale_update = expired_by(4);
    owner.update(Metacache {
        status: SCAN_STATE_STARTED, last_update: stale_update, last_handout: Timestamp::now(), ..Default::default()
    });
    assert!(owner.last_handout.is_equal(stale_update));
    assert_eq!(owner.error, "client not seen");
}

#[test]
fn cache_updates_clamp_skewed_peer_clocks_and_preserve_a_new_not_found_flag() {
    let mut cache = Metacache { status: SCAN_STATE_STARTED, last_handout: expired_by(2), ..Default::default() };
    let ahead = Timestamp::now() + Duration::from_mins(2);
    cache.update(Metacache { status: SCAN_STATE_STARTED, last_handout: ahead, last_update: ahead, file_not_found: true, ..Default::default() });
    assert!(cache.last_handout.is_equal(cache.last_update));
    assert!(cache.last_handout.is_before(ahead));
    assert!(cache.file_not_found);
    assert_eq!(cache.status, SCAN_STATE_STARTED);
    assert!(cache.error.is_empty());
}

#[test]
fn preserving_the_current_reference_retention_marks_recent_failed_listings_as_discardable() {
    let now = Timestamp::now();
    let mut failed = Metacache { status: SCAN_STATE_ERROR, ended: now, last_handout: now, last_update: now, ..Default::default() };
    assert!(!failed.worth_keeping());
    failed.last_update = expired_by(6);
    assert!(failed.worth_keeping());
    let unstarted = Metacache { last_update: now, ..Default::default() };
    assert!(!unstarted.worth_keeping());
}

#[derive(Default)]
struct RecordingHost(Mutex<Vec<(String, String)>>);

#[async_trait::async_trait]
impl MetacacheHost for RecordingHost {
    fn debug_log(&self) -> bool { true }
    fn delete_all_support(&self) -> DeleteAllSupport { DeleteAllSupport::Supported }

    async fn delete_all(&self, _context: &Ctx, volume: &str, prefix: &str) {
        self.0.lock().unwrap().push((volume.into(), prefix.into()));
    }
}

#[tokio::test]
async fn the_cache_deletes_only_its_system_prefix_on_a_host_with_an_object_layer() {
    let context = Ctx::background();
    let host = RecordingHost::default();
    Metacache::default().delete(&context, &host).await;
    Metacache { bucket: "archives".into(), ..Default::default() }.delete(&context, &host).await;
    assert!(host.0.lock().unwrap().is_empty());

    let cache = Metacache { bucket: "archives".into(), id: "monthly".into(), ..Default::default() };
    cache.delete(&context, &DefaultMetacacheHost).await;
    cache.delete(&context, &host).await;
    assert_eq!(*host.0.lock().unwrap(), [(host.sys_dirs().meta().into(), metacache_prefix_for_id("archives", "monthly"))]);

    let host = DefaultMetacacheHost;
    assert!(!host.debug_log() && !host.object_layer_ready());
    assert_eq!(host.delete_all_support(), DeleteAllSupport::NoObjectLayer);
    let metadata = host.bucket_listing_meta(&context, "archives").await;
    assert!(metadata.lifecycle.is_none() && metadata.versioning.is_none());
    assert!(host.bucket_versioning("archives").await.is_none());
    assert!(!host.decrypter().decrypts());
    assert!(!host.trigger_expiry_and_repl(&context, &ListPathOptions::default(), &mut MetaCacheEntry::default()));
    host.delete_all(&context, "archives", "monthly").await;
}

struct ScriptedPeer {
    requests: Mutex<Vec<Metacache>>,
    states: Mutex<VecDeque<Option<u8>>>,
}

#[async_trait::async_trait]
impl MetacachePeer for ScriptedPeer {
    async fn update_metacache_listing(&self, _context: &Ctx, mut cache: Metacache) -> anyhow::Result<Metacache> {
        self.requests.lock().unwrap().push(cache.clone());
        let state = self.states.lock().unwrap().pop_front().expect("unexpected keep-alive request");
        cache.status = state.ok_or_else(|| anyhow::anyhow!("peer disconnected"))?;
        cache.filter = "owner-confirmed".into();
        Ok(cache)
    }

    async fn get_metacache_listing(&self, _context: &Ctx, _listing: ListPathOptions) -> anyhow::Result<Metacache> {
        panic!("refreshing an existing cache should send an update")
    }
}

#[tokio::test(start_paused = true)]
async fn the_listing_refresh_retries_a_peer_and_uses_its_state_until_completion() {
    for host in [Arc::new(RecordingHost::default()) as Arc<dyn MetacacheHost>, Arc::new(DefaultMetacacheHost)] {
        let peer = Arc::new(ScriptedPeer {
            requests: Mutex::new(Vec::new()),
            states: Mutex::new([None, Some(SCAN_STATE_STARTED), Some(SCAN_STATE_SUCCESS)].into()),
        });
        let request = Ctx::background();
        let cache = Metacache { id: "reports".into(), status: SCAN_STATE_STARTED, ..Default::default() };
        cache.clone().keep_alive(&request, peer.clone(), host).await;
        {
            let calls = peer.requests.lock().unwrap();
            assert_eq!(calls.len(), 3);
            assert!(calls.iter().all(|call| call.id == "reports" && !call.last_handout.is_zero()));
            assert!(calls[0].filter.is_empty() && calls[1].filter.is_empty());
            assert_eq!(calls[2].filter, "owner-confirmed");
        }
        request.cancel();
        cache.keep_alive(&request, peer.clone(), Arc::new(DefaultMetacacheHost)).await;
        assert_eq!(peer.requests.lock().unwrap().len(), 3);
    }
}

#[test]
fn a_prefix_uses_the_directory_that_contains_its_last_component() {
    for (prefix, base) in [("", ""), ("report", ""), ("/report", ""), ("reports/year/file", "reports/year/"), ("reports/year/", "reports/year/")] {
        assert_eq!(base_dir_from_prefix(prefix), base, "{prefix:?}");
    }
}
