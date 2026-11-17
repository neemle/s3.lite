//! DOS-83 multi-pool parity regressions found by scripts/go_oracle/multipool_suite.sh (Go reference vs Rust on the same drives).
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
        StartTime: chrono::DateTime::parse_from_rfc3339("2026-11-14T01:02:03.5Z").unwrap().into(),
        StartSize: 10,
        TotalSize: 100,
        CurrentSize: 20,
        QueuedBuckets: vec!["a".into(), "b/prefix".into()],
        DecommissionedBuckets: vec!["c".into()],
        Bucket: "a".into(),
        Prefix: "p".into(),
        Object: "o".into(),
        ItemsDecommissioned: 3,
        ItemsDecommissionFailed: 1,
        BytesDone: 30,
        BytesFailed: 4,
        ..Default::default()
    };
    let st = PoolStatus { ID: 1, CmdLine: "/data/p{1...4}".into(), LastUpdate: info.StartTime, Decommission: Some(info) };
    let v = serde_json::to_value(&st).unwrap();
    let mut top: Vec<&str> = v.as_object().unwrap().keys().map(std::string::String::as_str).collect();
    top.sort();
    assert_eq!(top, ["cmdline", "decommissionInfo", "id", "lastUpdate"]);
    let mut keys: Vec<&str> = v["decommissionInfo"].as_object().unwrap().keys().map(std::string::String::as_str).collect();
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
    let st = PoolStatus { Decommission: Some(PoolDecommissionInfo::default()), ..Default::default() };
    let v = serde_json::to_value(&st).unwrap();
    assert_eq!(v["lastUpdate"], "0001-01-01T00:00:00Z");
    assert_eq!(v["decommissionInfo"]["startTime"], "0001-01-01T00:00:00Z");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn workers_wait_does_not_queue_ahead_of_take() {
    let wk = Arc::new(workers::New(2).unwrap());
    let done = Arc::new(AtomicUsize::new(0));
    // the "lister": one ticket for itself, one more per entry, taken from inside the loop
    wk.Take().await;
    {
        let (wk, done) = (wk.clone(), done.clone());
        tokio::spawn(async move {
            for _ in 0..6 {
                tokio::time::sleep(Duration::from_millis(15)).await; // Wait() is parked before the first Take()
                wk.Take().await;
                let (wk, done) = (wk.clone(), done.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    done.fetch_add(1, Ordering::SeqCst);
                    wk.Give();
                });
            }
            wk.Give();
        });
    }
    tokio::time::timeout(Duration::from_secs(10), wk.Wait()).await.expect("Wait() deadlocked against Take()");
    assert_eq!(done.load(Ordering::SeqCst), 6, "Wait() returned before every entry was processed");
    // Wait() does not consume tickets: both are available again
    assert!(wk.TryTake());
    assert!(wk.TryTake());
    assert!(!wk.TryTake());
}
