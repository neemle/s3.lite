//! pkg::os, pkg::sync::errgroup, internal::init, internal::net, dynamic timeouts.
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::dynamic_timeouts::*;
use s3lite_kernel::internal::net::{get_interface_net_stats, NetDevLine};
use s3lite_kernel::pkg::os;
use s3lite_kernel::pkg::sync::errgroup;
use std::io::{Error as IoError, ErrorKind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn io(kind: ErrorKind) -> anyhow::Error {
    anyhow::Error::new(IoError::new(kind, "x"))
}

// ---- pkg::os ----

#[test]
fn os_error_predicates_use_the_io_kind_then_the_message() {
    assert!(os::is_not_exist(&io(ErrorKind::NotFound)));
    assert!(os::is_not_exist(&anyhow!("open x: no such file or directory")));
    assert!(os::is_not_exist(&anyhow!("file does not exist")));
    assert!(os::is_not_exist(&anyhow!("The system cannot find the path specified.")));
    assert!(os::is_not_exist(&io(ErrorKind::NotFound).context("wrapped")), "kind found through the chain");
    assert!(!os::is_not_exist(&io(ErrorKind::PermissionDenied)));
    assert!(!os::is_not_exist(&anyhow!("other")));

    assert!(os::is_exist(&io(ErrorKind::AlreadyExists)));
    assert!(os::is_exist(&anyhow!("mkdir x: file exists")));
    assert!(os::is_exist(&anyhow!("file already exists")));
    assert!(os::is_exist(&anyhow!("rmdir: directory not empty")));
    assert!(!os::is_exist(&io(ErrorKind::NotFound)));

    assert!(os::is_permission(&io(ErrorKind::PermissionDenied)));
    assert!(os::is_permission(&anyhow!("open: permission denied")));
    assert!(!os::is_permission(&anyhow!("nope")));

    assert!(os::is_timeout(&io(ErrorKind::TimedOut)));
    assert!(!os::is_timeout(&anyhow!("timed out")), "only the io kind counts for timeouts");
    assert!(!os::is_timeout(&io(ErrorKind::NotFound)));
}

#[test]
fn os_err_not_exist_sentinel_is_recognised() {
    let e = os::err_not_exist();
    assert_eq!(e.to_string(), "file does not exist");
    assert!(os::is_not_exist(&e));
    let real = std::fs::read("/definitely/not/here").unwrap_err();
    assert!(os::is_not_exist(&real.into()));
}

// ---- errgroup ----

// Tasks are passed as boxed trait objects so that each `GroupTask` impl and `Group::Go` is exercised through a single
// instantiation covering all of its branches.
type Fut = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>;
type Blocking = Box<dyn FnOnce() -> anyhow::Result<()> + Send>;
type AsyncFn = Box<dyn FnOnce() -> Fut + Send>;

fn fut(f: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static) -> Fut {
    Box::pin(f)
}
fn blocking(f: impl FnOnce() -> anyhow::Result<()> + Send + 'static) -> Blocking {
    Box::new(f)
}
fn async_fn(f: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static) -> AsyncFn {
    Box::new(move || fut(f))
}

#[tokio::test]
async fn errgroup_collects_one_error_slot_per_index() {
    let g = errgroup::with_n_errs(4);
    g.go(fut(async { Ok(()) }), 0);
    g.go(fut(async { Err(anyhow!("slot 1 failed")) }), 1);
    g.go(blocking(|| Err(anyhow!("blocking slot 2 failed"))), 2);
    g.go(async_fn(async { Ok(()) }), 3);
    let errs = g.wait().await;
    assert_eq!(errs.len(), 4);
    assert!(errs[0].is_none());
    assert_eq!(errs[1].as_ref().unwrap().to_string(), "slot 1 failed");
    assert_eq!(errs[2].as_ref().unwrap().to_string(), "blocking slot 2 failed");
    assert!(errs[3].is_none());
    // Wait resets the slots: the group is reusable
    g.go(fut(async { Err(anyhow!("second round")) }), 0);
    let errs = g.wait().await;
    assert_eq!(errs[0].as_ref().unwrap().to_string(), "second round");
    assert!(errs[1].is_none());
}

#[tokio::test]
async fn errgroup_ignores_out_of_range_indexes_and_the_zero_group() {
    let g = errgroup::Group::default();
    g.go(fut(async { Err(anyhow!("nowhere to store this")) }), 5);
    assert!(g.wait().await.is_empty());
    let g = errgroup::with_n_errs(1);
    g.go(fut(async { Err(anyhow!("lost")) }), 1);
    assert_eq!(g.wait().await.len(), 1);
    assert!(g.wait().await[0].is_none(), "nothing pending");
}

#[tokio::test]
async fn errgroup_turns_panics_into_errors_and_keeps_other_tasks_running() {
    let ran = Arc::new(AtomicUsize::new(0));
    let g = errgroup::with_n_errs(4);
    g.go(fut(async { panic!("task exploded") }), 0);
    let r = ran.clone();
    g.go(
        fut(async move {
            r.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }),
        1,
    );
    g.go(blocking(|| -> anyhow::Result<()> { panic!("blocking task exploded") }), 2);
    g.go(async_fn(async { panic!("async closure exploded") }), 3);
    let errs = g.wait().await;
    assert_eq!(errs[0].as_ref().unwrap().to_string(), "errgroup: task panicked");
    assert!(errs[1].is_none());
    assert!(errs[2].as_ref().unwrap().to_string().starts_with("errgroup: task panicked"));
    assert_eq!(errs[3].as_ref().unwrap().to_string(), "errgroup: task panicked");
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn errgroup_concurrency_limit_bounds_parallelism() {
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let g = errgroup::with_n_errs(8).with_concurrency(2);
    for i in 0..8 {
        let (running, peak) = (running.clone(), peak.clone());
        g.go(
            fut(async move {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(20)).await;
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            }),
            i,
        );
    }
    assert!(g.wait().await.iter().all(Option::is_none));
    assert!(peak.load(Ordering::SeqCst) <= 2, "peak {}", peak.load(Ordering::SeqCst));
    assert!(peak.load(Ordering::SeqCst) >= 1);
    // 0 keeps the group unlimited
    let g = errgroup::with_n_errs(1).with_concurrency(0);
    g.go(fut(async { Ok(()) }), 0);
    assert!(g.wait().await[0].is_none());
}

#[tokio::test]
async fn errgroup_accepts_plain_futures_and_closures_too() {
    let g = errgroup::with_n_errs(3);
    g.go(async { Err(anyhow!("plain future")) }, 0);
    g.go(|| Err(anyhow!("plain closure")), 1);
    g.go(|| async { Err(anyhow!("plain async closure")) }, 2);
    let errs = g.wait().await;
    let texts: Vec<String> = errs.iter().map(|e| e.as_ref().unwrap().to_string()).collect();
    assert_eq!(texts, vec!["plain future", "plain closure", "plain async closure"]);
}

// ---- internal::init / internal::net ----

#[test]
fn init_sets_the_process_time_zone_to_utc() {
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("TZ", "Europe/Paris") };
    s3lite_kernel::internal::init::init();
    assert_eq!(std::env::var("TZ").unwrap(), "UTC");
}

#[test]
fn interface_stats_for_loopback_and_unknown_interfaces() {
    let e = get_interface_net_stats("definitely-not-an-interface0").unwrap_err();
    assert_eq!(e.to_string(), "definitely-not-an-interface0 interface not found");
    let lo = get_interface_net_stats("lo").unwrap();
    assert_eq!(lo.name, "lo");
}

#[test]
fn net_dev_line_add_and_json_names() {
    let mut a = NetDevLine { name: "eth0".into(), rx_bytes: 1, rx_packets: 2, rx_errors: 3, rx_dropped: 4, rx_fifo: 5, rx_frame: 6, rx_compressed: 7, rx_multicast: 8, tx_bytes: 9, tx_packets: 10, tx_errors: 11, tx_dropped: 12, tx_fifo: 13, tx_collisions: 14, tx_carrier: 15, tx_compressed: 16 };
    let b = a.clone();
    a.add(&b);
    assert_eq!(a.name, "eth0", "the name is kept");
    assert_eq!((a.rx_bytes, a.rx_packets, a.rx_errors, a.rx_dropped, a.rx_fifo, a.rx_frame, a.rx_compressed, a.rx_multicast), (2, 4, 6, 8, 10, 12, 14, 16));
    assert_eq!((a.tx_bytes, a.tx_packets, a.tx_errors, a.tx_dropped, a.tx_fifo, a.tx_collisions, a.tx_carrier, a.tx_compressed), (18, 20, 22, 24, 26, 28, 30, 32));
    let v: serde_json::Value = serde_json::to_value(&b).unwrap();
    for k in ["name", "rx_bytes", "rx_packets", "rx_errors", "rx_dropped", "rx_fifo", "rx_frame", "rx_compressed", "rx_multicast", "tx_bytes", "tx_packets", "tx_errors", "tx_dropped", "tx_fifo", "tx_collisions", "tx_carrier", "tx_compressed"] {
        assert!(v.get(k).is_some(), "{k}");
    }
    assert_eq!(v["tx_compressed"], 16);
    // missing fields decode to zero
    let d: NetDevLine = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
    assert_eq!(d, NetDevLine { name: "x".into(), ..Default::default() });
}

#[test]
fn net_dev_line_from_procfs_device_status() {
    let state = procfs::net::DeviceStatus {
        name: "eth9".into(),
        recv_bytes: 1,
        recv_packets: 2,
        recv_errs: 3,
        recv_drop: 4,
        recv_fifo: 5,
        recv_frame: 6,
        recv_compressed: 7,
        recv_multicast: 8,
        sent_bytes: 9,
        sent_packets: 10,
        sent_errs: 11,
        sent_drop: 12,
        sent_fifo: 13,
        sent_colls: 14,
        sent_carrier: 15,
        sent_compressed: 16,
    };
    let l = NetDevLine::from(state);
    assert_eq!((l.name.as_str(), l.rx_bytes, l.rx_packets, l.rx_errors, l.rx_dropped, l.rx_fifo, l.rx_frame, l.rx_compressed, l.rx_multicast), ("eth9", 1, 2, 3, 4, 5, 6, 7, 8));
    assert_eq!((l.tx_bytes, l.tx_packets, l.tx_errors, l.tx_dropped, l.tx_fifo, l.tx_collisions, l.tx_carrier, l.tx_compressed), (9, 10, 11, 12, 13, 14, 15, 16));
}

// ---- dynamic timeouts ----

fn opts(t: u64, m: u64, r: u64) -> DynamicTimeoutOpts {
    DynamicTimeoutOpts { timeout: Duration::from_secs(t), minimum: Duration::from_secs(m), retry_interval: Duration::from_secs(r) }
}

#[test]
fn dynamic_timeout_construction() {
    let d = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(2));
    assert_eq!(d.timeout(), Duration::from_secs(10));
    assert_eq!(d.retry_interval(), Duration::ZERO);
    let d = new_dynamic_timeout_with_opts(opts(10, 2, 3));
    assert_eq!((d.timeout(), d.retry_interval()), (Duration::from_secs(10), Duration::from_secs(3)));
    // a minimum above the timeout is clamped to it
    let d = new_dynamic_timeout(Duration::from_secs(5), Duration::from_secs(50));
    assert_eq!(d.minimum, Duration::from_secs(5).as_nanos() as i64);
    for (t, m) in [(0, 1), (1, 0)] {
        let message = s3lite_testkit::catch_panic(|| new_dynamic_timeout(Duration::from_secs(t), Duration::from_secs(m))).err().unwrap();
        assert_eq!(message, "newDynamicTimeout: negative or zero timeout");
    }
}

#[test]
fn dynamic_timeout_grows_after_many_failures() {
    let d = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(1));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        d.log_failure();
    }
    assert_eq!(d.timeout(), Duration::from_millis(12_500), "+25%");
    assert_eq!(d.entries.load(std::sync::atomic::Ordering::SeqCst), 0, "the log restarted");
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        d.log_failure();
    }
    assert_eq!(d.timeout(), Duration::from_nanos(15_625_000_000));
}

#[test]
fn dynamic_timeout_never_exceeds_the_cap() {
    let big = Duration::from_nanos((MAX_DYNAMIC_TIMEOUT - 1000) as u64);
    let d = new_dynamic_timeout(big, Duration::from_secs(1));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        d.log_failure();
    }
    assert_eq!(d.timeout(), Duration::from_nanos(MAX_DYNAMIC_TIMEOUT as u64));
}

#[test]
fn dynamic_timeout_shrinks_towards_the_slowest_success_and_respects_the_minimum() {
    let d = new_dynamic_timeout(Duration::from_secs(100), Duration::from_secs(10));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        d.log_success(Duration::from_secs(4));
    }
    // max 4s * 1.25 = 5s; the new timeout is the midpoint of 5s and 100s, 52.5s
    assert_eq!(d.timeout(), Duration::from_millis(52_500));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        d.log_success(Duration::from_millis(1));
    }
    assert!(d.timeout() < Duration::from_millis(52_500));
    for _ in 0..(40 * DYNAMIC_TIMEOUT_LOG_SIZE) {
        d.log_success(Duration::from_millis(1));
    }
    assert_eq!(d.timeout(), Duration::from_secs(10), "never below the minimum");
    // the minimum also lifts a timeout that growth would leave too small
    let d = new_dynamic_timeout(Duration::from_secs(2), Duration::from_secs(2));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        d.log_success(Duration::from_millis(1));
    }
    assert_eq!(d.timeout(), Duration::from_secs(2));
}

#[test]
fn dynamic_timeout_in_between_failure_rates_keep_the_timeout() {
    let d = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(1));
    // 3 failures of 16 = 18.75%: between the 10% and 33% thresholds
    for _ in 0..3 {
        d.log_failure();
    }
    for _ in 0..(DYNAMIC_TIMEOUT_LOG_SIZE - 3) {
        d.log_success(Duration::from_secs(1));
    }
    assert_eq!(d.timeout(), Duration::from_secs(10));
}

#[test]
fn dynamic_timeout_ignores_negative_entries_and_overflowing_logs() {
    let d = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(10));
    d.log_entry(-5);
    assert_eq!(d.entries.load(std::sync::atomic::Ordering::SeqCst), 0);
    // entries beyond the log size (racing loggers) are dropped without panicking
    d.entries.store(DYNAMIC_TIMEOUT_LOG_SIZE as i64, std::sync::atomic::Ordering::SeqCst);
    d.log_entry(1);
    assert_eq!(d.timeout(), Duration::from_secs(10));
}

#[test]
fn dynamic_timeout_growth_is_raised_to_the_minimum() {
    let d = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(5));
    d.timeout.store(1, std::sync::atomic::Ordering::SeqCst); // below the minimum, e.g. set externally
    d.adjust([MAX_DURATION; DYNAMIC_TIMEOUT_LOG_SIZE]);
    assert_eq!(d.timeout(), Duration::from_secs(5));
}

#[test]
fn dynamic_timeout_adjust_directly() {
    let d = new_dynamic_timeout(Duration::from_secs(10), Duration::from_nanos(1));
    let mut entries = [MAX_DURATION; DYNAMIC_TIMEOUT_LOG_SIZE];
    d.adjust(entries);
    assert_eq!(d.timeout(), Duration::from_millis(12_500));
    entries = [0; DYNAMIC_TIMEOUT_LOG_SIZE];
    d.adjust(entries);
    assert!(d.timeout() < Duration::from_millis(12_500), "all-zero successes pull it down");
    assert_eq!(DYNAMIC_TIMEOUT_INCREASE_THRESHOLD_PCT, 0.33);
    assert_eq!(DYNAMIC_TIMEOUT_DECREASE_THRESHOLD_PCT, 0.10);
}

#[test]
fn dynamic_timeout_keeps_a_timeout_that_is_already_below_the_slowest_success() {
    let d = new_dynamic_timeout(Duration::from_secs(1), Duration::from_millis(1));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        d.log_success(Duration::from_secs(10));
    }
    assert_eq!(d.timeout(), Duration::from_secs(1), "no decrease when successes are slower than the timeout");
}
