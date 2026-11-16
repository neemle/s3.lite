//! Slow synchronous grid handlers must not starve the tokio runtime.
//!
//! A single-shot handler is a plain `Fn(Vec<u8>)`: it takes locks, reads drives and may call `s3lite_rt::block_on`.
//! Before the fix `handleRequest` called it directly inside a `tokio::spawn`ed task, so N concurrent slow handlers
//! occupied N worker threads: with N >= workers the whole runtime (the timers, the connection pump, every other
//! request) stood still until a handler returned. Now the call runs on the blocking pool. The test uses a runtime
//! with two workers and eight handlers that each hold a thread for 600 ms, and requires that
//!  * a 10 ms ticker task on the same runtime never stalls for more than a fraction of that time,
//!  * a quick request on the same connection is answered while all slow handlers are still running,
//!  * the slow handlers really ran concurrently (total time of the batch is far below 8 x 600 ms / 2 workers).
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SLOW: Duration = Duration::from_millis(600);
const CALLS: usize = 8;

fn register_slow(m: &Manager, running: Arc<AtomicUsize>, peak: Arc<AtomicUsize>) {
    let h: SingleHandlerFn = Arc::new(move |payload: Vec<u8>| {
        if payload != b"slow" {
            return (Some(payload), None);
        }
        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(SLOW);
        running.fetch_sub(1, Ordering::SeqCst);
        (Some(payload), None)
    });
    m.RegisterSingleHandler(handlerTest, h, &[]).unwrap();
}

/// The longest gap between two ticks of a 10 ms interval until `stop` is set.
async fn ticker(stop: Arc<AtomicBool>) -> Duration {
    let mut worst = Duration::ZERO;
    let mut last = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(10)).await;
        worst = worst.max(last.elapsed());
        last = Instant::now();
    }
    worst
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_slow_sync_handlers_do_not_starve_the_runtime() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (running, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    register_slow(&grid.Managers[0], running.clone(), peak.clone());
    register_slow(&grid.Managers[1], running.clone(), peak.clone());
    let conn = grid.Managers[0].Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let tick = tokio::spawn(ticker(stop.clone()));
    let started = Instant::now();
    let calls: Vec<_> = (0..CALLS)
        .map(|_| {
            let conn = conn.clone();
            tokio::spawn(async move { conn.Request(Ctx::background(), handlerTest, b"slow").await })
        })
        .collect();
    // all handlers are running (or queued behind the two workers' worth of threads) now
    tokio::time::sleep(Duration::from_millis(150)).await;
    let quick = Instant::now();
    let echoed = conn.Request(Ctx::background(), handlerTest, b"fast").await.unwrap();
    let quick = quick.elapsed();
    assert_eq!(echoed, b"fast");
    for c in calls {
        assert_eq!(c.await.unwrap().unwrap(), b"slow");
    }
    let total = started.elapsed();
    stop.store(true, Ordering::SeqCst);
    let worst = tick.await.unwrap();

    assert!(quick < SLOW / 2, "a quick request waited {quick:?} behind slow handlers");
    assert!(worst < SLOW / 2, "the runtime stalled for {worst:?} while handlers were blocking");
    assert!(peak.load(Ordering::SeqCst) > 2, "handlers never overlapped beyond the 2 workers: peak {peak:?}");
    assert!(total < SLOW * 3, "{CALLS} slow handlers took {total:?}, they were serialised on the workers");
    grid.Cleanup();
}
