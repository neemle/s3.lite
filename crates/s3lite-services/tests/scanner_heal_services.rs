//! The heal and scanner services read their state from explicit handles (`ObjectLayerDeps`, `ScannerService`,
//! `HealState`) and not from `app()`: an independent state is a value a test builds, and the entry points take it.
#![allow(non_snake_case)]
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_state::Svc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn partial(bucket: &str) -> PartialOperation {
    PartialOperation { Bucket: bucket.to_string(), Object: "o".to_string(), ..Default::default() }
}

/// A scanner service over its own state: no process state is read or written.
fn own_scanner() -> ScannerService {
    ScannerService {
        scanner: Box::leak(Box::new(ScannerState::new())),
        heal: Box::leak(Box::new(HealState::new())),
        leader_lock: Box::leak(Box::new(Svc::new())),
    }
}

fn yields(svc: &ScannerService) -> u64 {
    svc.scanner.scanner_metrics.operations[scannerMetricYield as usize].load(Ordering::SeqCst)
}

#[test]
fn standalone_deps_own_their_heal_scanner_and_lock_handles() {
    let (a, b) = (ObjectLayerDeps::standalone(), ObjectLayerDeps::standalone());
    assert!(!std::ptr::eq(a.heal, b.heal));
    assert!(!std::ptr::eq(a.scanner, b.scanner));
    assert!(!std::ptr::eq(a.heal, &app().heal), "the heal state of the running server is not shared");
    assert!(!std::ptr::eq(a.scanner, &app().scanner));
    assert!(!std::ptr::eq(a.lock_server, &app().infra.lock_server));
    assert!(!std::ptr::eq(a.grid, &app().infra.grid));
    assert!(!Arc::ptr_eq(&a.shared_lock_timeout, &b.shared_lock_timeout));
    assert!(a.lock_server.read().is_none(), "no lock REST handler ran: callers get a private local locker");
    assert!(a.grid.load().is_none());
}

#[test]
fn the_deps_of_the_running_server_share_the_heal_scanner_and_lock_handles() {
    let d = ObjectLayerDeps::from_app();
    assert!(std::ptr::eq(d.heal, &app().heal));
    assert!(std::ptr::eq(d.scanner, &app().scanner));
    assert!(std::ptr::eq(d.lock_server, &app().infra.lock_server));
    assert!(std::ptr::eq(d.grid, &app().infra.grid));
    assert!(Arc::ptr_eq(&d.shared_lock_timeout, &app().infra.shared_lock_timeout));
}

#[test]
fn the_scanner_service_of_the_process_points_into_the_process_state() {
    let svc = ScannerService::of(app());
    assert!(std::ptr::eq(svc.scanner, &app().scanner));
    assert!(std::ptr::eq(svc.heal, &app().heal));
    assert!(std::ptr::eq(svc.leader_lock, &app().infra.leader_lock));
}

#[tokio::test]
async fn a_partial_operation_is_queued_for_the_mrf_healer() {
    let heal = HealState::new();
    heal.addPartialOp(partial("b1"));
    let got = heal.mrf_state.opChRx.lock().await.try_recv().expect("queued");
    assert_eq!(got.Bucket, "b1");
    assert!(heal.mrf_state.opChRx.lock().await.try_recv().is_err(), "queued once");
}

#[tokio::test]
async fn the_mrf_test_hook_takes_a_partial_operation_in_place_of_the_queue() {
    let heal = HealState::new();
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let hook: Box<dyn Fn(PartialOperation) + Send + Sync> = Box::new(move |op| sink.lock().push(op.Bucket));
    heal.mrf_partial_op_hook.store(Some(Arc::new(hook)));

    heal.addPartialOp(partial("b2"));
    assert_eq!(*seen.lock(), vec!["b2".to_string()]);
    assert!(heal.mrf_state.opChRx.lock().await.try_recv().is_err(), "the hook replaces the queue");

    // the queue itself (mrfState) never looks at the hook
    heal.mrf_state.addPartialOp(partial("b3"));
    assert_eq!(heal.mrf_state.opChRx.lock().await.try_recv().unwrap().Bucket, "b3");
    assert_eq!(seen.lock().len(), 1);
}

#[tokio::test]
async fn two_heal_states_queue_independently() {
    let (a, b) = (HealState::new(), HealState::new());
    a.addPartialOp(partial("only-a"));
    assert!(b.mrf_state.opChRx.lock().await.try_recv().is_err());
    assert_eq!(a.mrf_state.opChRx.lock().await.try_recv().unwrap().Bucket, "only-a");
}

#[tokio::test]
async fn the_scanner_service_counts_the_time_the_scanner_yielded() {
    let svc = own_scanner();
    let ctx = Ctx::background();
    assert_eq!(yields(&svc), 0);

    // factor 2: 5 ms of work yields 10 ms
    svc.sleep(&ctx, Duration::from_millis(5)).await;
    assert_eq!(yields(&svc), 1);
    // too small a sleep is skipped and not counted
    svc.sleep(&ctx, Duration::from_micros(10)).await;
    assert_eq!(yields(&svc), 1);

    // the timer variant counts when it is awaited
    let wait = svc.timer(&ctx);
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert!(wait.await.is_some());
    assert_eq!(yields(&svc), 2);
}

#[tokio::test]
async fn a_scanner_sleep_that_is_cut_short_is_not_counted() {
    let svc = own_scanner();
    let ctx = Ctx::background().child();
    let cancel = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(5)).await;
        cancel.cancel();
    });
    // 400 ms of work would yield 800 ms, the context ends it after 5 ms
    svc.sleep(&ctx, Duration::from_millis(400)).await;
    assert_eq!(yields(&svc), 0);
}

#[tokio::test]
async fn the_sleeper_reports_the_time_it_slept_and_a_plain_sleeper_counts_nothing() {
    let sleeper = newDynamicSleeper(2.0, Duration::from_secs(1), false);
    assert_eq!(sleeper.Sleep(&Ctx::background(), Duration::from_millis(5)).await, Some(Duration::from_millis(10)));
    assert_eq!(sleeper.Sleep(&Ctx::background(), Duration::from_micros(10)).await, None);
    // the cap bounds the time
    let capped = newDynamicSleeper(100.0, Duration::from_millis(20), false);
    assert_eq!(capped.Sleep(&Ctx::background(), Duration::from_millis(50)).await, Some(Duration::from_millis(20)));
}
