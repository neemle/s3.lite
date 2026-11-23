//! The heal and scanner services read their state from explicit handles (`ObjectLayerDeps`, `ScannerService`,
//! `HealState`) and not from a process-wide accessor: an independent state is a value a test builds, and the entry points take it.
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_heal::heal_ports::HealSlots;
use s3lite_heal::mrf::MrfQueue;
use s3lite_iam::IamStoreSlots;
use s3lite_kernel::domain::kernel::dynamic_sleeper::new_dynamic_sleeper;
use s3lite_pools::{ObjectLayerDeps, ObjectLayerDepsFromState};
use s3lite_replication::bucket_replication::capped;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AppState, ScannerService, heal};
use s3lite_service_core::cmd::heal_types::PartialOperation;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn partial(bucket: &str) -> PartialOperation {
    PartialOperation { bucket: bucket.to_string(), object: "o".to_string(), ..Default::default() }
}

/// A scanner service over its own state: no process state is read or written.
fn own_scanner() -> ScannerService {
    ScannerService::of(Box::leak(Box::new(AppState::new())))
}

fn yields(svc: &ScannerService) -> u64 {
    svc.scanner.scanner_metrics.operations[ScannerMetricYield as usize].load(Ordering::SeqCst)
}

#[test]
fn standalone_deps_own_their_heal_scanner_and_lock_handles() {
    let state = Box::leak(Box::new(AppState::new()));
    let (test_standalone, second_standalone) = (ObjectLayerDeps::standalone(), ObjectLayerDeps::standalone());
    assert!(!std::ptr::eq(test_standalone.heal, second_standalone.heal));
    assert!(!std::ptr::eq(test_standalone.scanner, second_standalone.scanner));
    assert!(!std::ptr::eq(test_standalone.heal, &state.heal), "the heal state of another state is not shared");
    assert!(!std::ptr::eq(test_standalone.scanner, &state.scanner));
    assert!(!std::ptr::eq(test_standalone.lock_server, &state.infra.lock_server));
    assert!(!std::ptr::eq(test_standalone.grid, &state.infra.grid));
    assert!(!Arc::ptr_eq(&test_standalone.shared_lock_timeout, &second_standalone.shared_lock_timeout));
    assert!(test_standalone.lock_server.read().is_none(), "no lock REST handler ran: callers get a private local locker");
    assert!(test_standalone.grid.load().is_none());
}

#[test]
fn the_deps_of_a_state_share_its_heal_scanner_and_lock_handles() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let test_state = ObjectLayerDeps::from_state(state);
    assert!(std::ptr::eq(test_state.heal, &state.heal));
    assert!(std::ptr::eq(test_state.scanner, &state.scanner));
    assert!(std::ptr::eq(test_state.lock_server, &state.infra.lock_server));
    assert!(std::ptr::eq(test_state.grid, &state.infra.grid));
    assert!(Arc::ptr_eq(&test_state.shared_lock_timeout, &state.infra.shared_lock_timeout));
}

#[test]
fn the_scanner_service_of_a_state_points_into_that_state() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let svc = ScannerService::of(state);
    assert!(std::ptr::eq(svc.scanner, &state.scanner));
    assert!(std::ptr::eq(svc.heal, &state.heal));
    assert!(std::ptr::eq(svc.leader_lock, &state.infra.leader_lock));
}

#[tokio::test]
async fn a_partial_operation_is_queued_for_the_mrf_healer() {
    let heal = HealState::new();
    heal.add_partial_op(partial("b1"));
    let got = heal.mrf_state().op_ch_rx.lock().await.try_recv().expect("queued");
    assert_eq!(got.bucket, "b1");
    assert!(heal.mrf_state().op_ch_rx.lock().await.try_recv().is_err(), "queued once");
}

#[tokio::test]
async fn the_mrf_test_hook_takes_a_partial_operation_in_place_of_the_queue() {
    let heal = HealState::new();
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let hook: Box<dyn Fn(PartialOperation) + Send + Sync> = Box::new(move |op| sink.lock().push(op.bucket));
    heal.mrf_partial_op_hook.store(Some(Arc::new(hook)));

    heal.add_partial_op(partial("b2"));
    assert_eq!(*seen.lock(), vec!["b2".to_string()]);
    assert!(heal.mrf_state().op_ch_rx.lock().await.try_recv().is_err(), "the hook replaces the queue");

    // the queue itself (mrfState) never looks at the hook
    heal.mrf_state().add_partial_op(partial("b3"));
    assert_eq!(heal.mrf_state().op_ch_rx.lock().await.try_recv().unwrap().bucket, "b3");
    assert_eq!(seen.lock().len(), 1);
}

#[tokio::test]
async fn two_heal_states_queue_independently() {
    let (heal_state, second_heal_state) = (HealState::new(), HealState::new());
    heal_state.add_partial_op(partial("only-a"));
    assert!(second_heal_state.mrf_state().op_ch_rx.lock().await.try_recv().is_err());
    assert_eq!(heal_state.mrf_state().op_ch_rx.lock().await.try_recv().unwrap().bucket, "only-a");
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
    let sleeper = new_dynamic_sleeper(2.0, Duration::from_secs(1), false);
    assert_eq!(sleeper.sleep(&Ctx::background(), Duration::from_millis(5)).await, Some(Duration::from_millis(10)));
    assert_eq!(sleeper.sleep(&Ctx::background(), Duration::from_micros(10)).await, None);
    // the cap bounds the time
    let capped = new_dynamic_sleeper(100.0, Duration::from_millis(20), false);
    assert_eq!(capped.sleep(&Ctx::background(), Duration::from_millis(50)).await, Some(Duration::from_millis(20)));
}
