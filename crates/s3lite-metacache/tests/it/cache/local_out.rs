use crate::common::*;
use s3lite_metacache::cmd::*;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::MetacachePeerRef;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use crate::cache::cache_an::{ago, started};
use crate::cache::cache_bucket::peer_state_case;

#[tokio::test]
async fn the_state_check_of_a_local_cache_reads_and_updates_the_local_manager() {
    env();
    let metacache_manager = manager().clone();
    let bucket = metacache_manager.get_bucket(&ctx(), "st-local").await;
    let mut list_path_options = opts("st-local");
    list_path_options.id = "l1".to_string();
    list_path_options.create = true;
    bucket.find_cache(list_path_options.clone());
    let none: MetacachePeerRef = manager().local_peer();
    assert!(!list_path_options.check_metacache_state(&ctx(), &none).await.expect("a running cache is fine"));

    // unknown id: the lookup answers a status-none cache
    let mut unknown = opts("st-local");
    unknown.id = "nope".to_string();
    assert!(unknown.check_metacache_state(&ctx(), &none).await.is_err());

    // silent for over a minute: error, and the local cache is marked failed
    bucket.mu.write().caches.get_mut("l1").unwrap().last_update = ago(2 * 60);
    let error = list_path_options.check_metacache_state(&ctx(), &none).await.unwrap_err();
    assert!(error.to_string().contains("timeout: list l1 not updated"));
    let value = bucket.mu.read().caches["l1"].clone();
    assert_eq!((value.status, value.error.as_str()), (SCAN_STATE_ERROR, "timeout: list l1 not updated"));
}

#[tokio::test]
async fn updating_the_listing_goes_to_the_peer_or_the_local_manager() {
    env();
    let metacache_manager = manager().clone();
    let bucket = metacache_manager.get_bucket(&ctx(), "ul").await;
    let mut list_path_options = opts("ul");
    list_path_options.id = "u1".to_string();
    list_path_options.create = true;
    bucket.find_cache(list_path_options.clone());

    let none: MetacachePeerRef = manager().local_peer();
    let mut done = started("u1", "ul");
    done.status = SCAN_STATE_SUCCESS;
    assert_eq!(list_path_options.update_metacache_listing(done.clone(), &none).await.unwrap().status, SCAN_STATE_SUCCESS);

    let part = Arc::new(FakePeer::default());
    let rpc: MetacachePeerRef = part.clone();
    list_path_options.update_metacache_listing(done, &rpc).await.unwrap();
    assert_eq!(part.updates.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn keep_alive_refreshes_the_hand_out_every_period_until_the_owner_stops_the_scan() {
    env();
    let part = Arc::new(FakePeer::default());
    let rpc: MetacachePeerRef = part.clone();
    let context = ctx().child();
    let metacache = started("k1", "ka");
    let cx2 = context.clone();
    let task = tokio::spawn(async move { metacache.keep_alive(&cx2, rpc, host()).await });

    // the period is a tenth of the client wait: 18 s
    tokio::time::sleep(Duration::from_secs(17)).await;
    assert_eq!(part.updates.lock().unwrap().len(), 0, "nothing before the first period");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(part.updates.lock().unwrap().len(), 1);
    tokio::time::sleep(Duration::from_secs(18)).await;
    assert_eq!(part.updates.lock().unwrap().len(), 2);

    // the owner reports the scan as finished: the loop ends by itself
    let mut done = started("k1", "ka");
    done.status = SCAN_STATE_SUCCESS;
    *part.answer.lock().unwrap() = Some(done);
    tokio::time::sleep(Duration::from_secs(18)).await;
    task.await.expect("keepAlive returned after the scan ended");
    assert_eq!(part.updates.lock().unwrap().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn keep_alive_stops_when_the_request_is_done_and_survives_peer_errors() {
    env();
    let part = Arc::new(FakePeer::default());
    part.fail.store(true, Ordering::SeqCst);
    let rpc: MetacachePeerRef = part.clone();
    let context = ctx().child();
    let cx2 = context.clone();
    let task = tokio::spawn(async move { started("k2", "ka").keep_alive(&cx2, rpc, host()).await });
    tokio::time::sleep(Duration::from_mins(1)).await;
    assert!(!task.is_finished(), "errors from the owner do not end the loop");
    context.cancel();
    task.await.expect("a canceled request ends the loop");
}

#[test]
fn a_hand_out_time_in_the_future_is_clamped_to_now() {
    env();
    let mut metacache = started("i", "b");
    metacache.last_handout = ago(100);
    let mut other_metacache = started("i", "b");
    other_metacache.last_handout = ago(-1000);
    other_metacache.last_update = ago(-1000);
    metacache.update(other_metacache);
    assert!(!metacache.last_handout.is_after(ago(-5)), "a peer with a wrong clock cannot push the hand-out into the future");
    assert!(metacache.last_handout.is_after(ago(30)));
}

#[tokio::test]
async fn above_the_entry_limit_caches_that_were_handed_out_lately_are_all_kept() {
    env();
    let bucket_metacache = new_bucket_metacache("lim-recent", false, host()).await;
    let total = METACACHE_MAX_ENTRIES + 3;
    {
        let mut value = bucket_metacache.mu.write();
        for i in 0..total {
            let id = format!("r{i:05}");
            value.caches.insert(id.clone(), started(&id, "lim-recent"));
        }
    }
    bucket_metacache.cleanup().await;
    assert_eq!(bucket_metacache.mu.read().caches.len(), total, "nothing is idle for three minutes, so nothing is dropped");
}

#[tokio::test]
async fn the_manager_hands_out_the_host_it_was_built_over() {
    env();
    assert!(manager().host().object_layer_ready(), "the fake host of this binary is ready");
}

#[tokio::test]
async fn the_state_check_accepts_a_finished_cache_that_was_updated_lately() {
    env();
    let mut done = started("s7", "st");
    done.status = SCAN_STATE_SUCCESS;
    done.ended = ago(1);
    let (value, sent) = peer_state_case(done, Some(Arc::new(FakePeer::default()))).await;
    assert!(matches!(value, Ok(true)) && sent.is_none(), "a finished cache says so");
}

#[tokio::test(start_paused = true)]
async fn keep_alive_reports_what_it_does_when_the_host_prints_debug_output() {
    env();
    let debug_host: Arc<dyn s3lite_metacache::MetacacheHost> = Arc::new(DebugHost);
    let period = Duration::from_secs(19);

    // a failing owner, then an owner that still scans, then one that finished the scan
    let part = Arc::new(FakePeer::default());
    part.fail.store(true, Ordering::SeqCst);
    let rpc: MetacachePeerRef = part.clone();
    let context = ctx().child();
    let (cx2, host2) = (context.clone(), debug_host.clone());
    let task = tokio::spawn(async move { started("kd", "ka").keep_alive(&cx2, rpc, host2).await });
    tokio::time::sleep(period).await;
    assert_eq!(part.updates.lock().unwrap().len(), 0, "the failed update is not recorded");
    part.fail.store(false, Ordering::SeqCst);
    tokio::time::sleep(period).await;
    assert_eq!(part.updates.lock().unwrap().len(), 1, "a running scan is refreshed");
    let mut done = started("kd", "ka");
    done.status = SCAN_STATE_SUCCESS;
    *part.answer.lock().unwrap() = Some(done);
    tokio::time::sleep(period).await;
    task.await.expect("the loop ends when the scan is over");
}

#[tokio::test]
async fn the_bucket_index_prints_debug_output_for_new_and_existing_caches() {
    env();
    let bucket_metacache = new_bucket_metacache("dbg", false, Arc::new(DebugHost)).await;
    let mut list_path_options = opts("dbg");
    list_path_options.id = "d1".to_string();
    list_path_options.create = true;
    assert_eq!(bucket_metacache.find_cache(list_path_options.clone()).status, SCAN_STATE_STARTED);
    assert_eq!(bucket_metacache.find_cache(list_path_options).status, SCAN_STATE_STARTED, "the existing cache is returned");
    let mut silent = started("odd", "dbg");
    silent.last_update = ago(5 * 60);
    bucket_metacache.mu.write().caches.insert("odd".to_string(), silent);
    bucket_metacache.cleanup().await;
    assert!(!bucket_metacache.mu.read().caches.contains_key("odd"));
}
