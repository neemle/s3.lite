//! DOS-83 multi-pool parity regressions found by the former multi-pool oracle suite (Go reference vs Rust on the same drives).
//!  * the admin pool status JSON of a decommission must carry exactly the fields of Go's `PoolDecommissionInfo` (`json:"-"` for the
//!    queue/bucket/object bookkeeping) and report Go's zero time for a pool that never decommissioned;
//!  * `Workers::Wait` must not queue ahead of `Take`: decommission / rebalance walks take a ticket per listed entry from inside the
//!    lister while the walk owner already sits in `Wait`, a fair `acquire_many` there deadlocks the walk.

use s3lite_api::cmd::*;
use s3lite_api::pkg::workers;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn decommission_status_json_has_the_go_fields_only() {
    let info = PoolDecommissionInfo {
        start_time: chrono::DateTime::parse_from_rfc3339("2026-11-14T01:02:03.5Z").unwrap().with_timezone(&chrono::Utc).into(),
        start_size: 10,
        total_size: 100,
        current_size: 20,
        queued_buckets: vec!["a".into(), "b/prefix".into()],
        decommissioned_buckets: vec!["c".into()],
        bucket: "a".into(),
        prefix: "p".into(),
        object: "o".into(),
        items_decommissioned: 3,
        items_decommission_failed: 1,
        bytes_done: 30,
        bytes_failed: 4,
        ..Default::default()
    };
    let state = PoolStatus { id: 1, cmd_line: "/data/p{1...4}".into(), last_update: info.start_time, decommission: Some(info) };
    let value = serde_json::to_value(&state).unwrap();
    let mut top: Vec<&str> = value.as_object().unwrap().keys().map(std::string::String::as_str).collect();
    top.sort();
    assert_eq!(top, ["cmdline", "decommissionInfo", "id", "lastUpdate"]);
    let mut keys: Vec<&str> = value["decommissionInfo"].as_object().unwrap().keys().map(std::string::String::as_str).collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "bytesDecommissioned", "bytesDecommissionedFailed", "canceled", "complete", "currentSize", "failed", "objectsDecommissioned",
            "objectsDecommissionedFailed", "startSize", "startTime", "totalSize"
        ]
    );
}

#[test]
fn pool_without_decommission_reports_go_zero_time() {
    let state = PoolStatus { decommission: Some(PoolDecommissionInfo::default()), ..Default::default() };
    let value = serde_json::to_value(&state).unwrap();
    assert_eq!(value["lastUpdate"], "0001-01-01T00:00:00Z");
    assert_eq!(value["decommissionInfo"]["startTime"], "0001-01-01T00:00:00Z");
}

fn spawn_entry_worker(wk: Arc<workers::Workers>, done: Arc<AtomicUsize>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(10)).await;
        done.fetch_add(1, Ordering::SeqCst);
        wk.give();
    });
}

fn spawn_lister(wk: Arc<workers::Workers>, done: Arc<AtomicUsize>) {
    tokio::spawn(async move {
        for _ in 0..6 {
            tokio::time::sleep(Duration::from_millis(15)).await; // Wait() is parked before the first Take()
            wk.take().await;
            spawn_entry_worker(wk.clone(), done.clone());
        }
        wk.give();
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn workers_wait_does_not_queue_ahead_of_take() {
    let wk = Arc::new(workers::new(2).unwrap());
    let done = Arc::new(AtomicUsize::new(0));
    // the "lister": one ticket for itself, one more per entry, taken from inside the loop
    wk.take().await;
    spawn_lister(wk.clone(), done.clone());
    tokio::time::timeout(Duration::from_secs(10), wk.wait()).await.expect("Wait() deadlocked against Take()");
    assert_eq!(done.load(Ordering::SeqCst), 6, "Wait() returned before every entry was processed");
    // Wait() does not consume tickets: both are available again
    assert!(wk.try_take());
    assert!(wk.try_take());
    assert!(!wk.try_take());
}
