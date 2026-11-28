use super::*;
use crate::cmd::{AppState, new_shared_lock};
use crate::scanner_objects_tests::ScannerObjects;
use s3lite_config::internal::config::heal::Config;

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test]
async fn a_cycle_document_supports_legacy_counts_and_the_current_format() {
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let object_api: Arc<dyn ObjectLayer> = store.clone();
    assert_eq!(load_cycle_info(&ctx, &object_api).await.next, 0);

    let legacy = 7_u64.to_le_bytes().to_vec();
    store.documents.lock().unwrap().insert(DATA_USAGE_BLOOM_NAME_PATH.into(), legacy.clone());
    assert_eq!(load_cycle_info(&ctx, &object_api).await.next, 7);

    let cycle = CurrentScannerCycle { next: 7, current: 6, ..Default::default() };
    store.documents.lock().unwrap().insert(DATA_USAGE_BLOOM_NAME_PATH.into(), cycle.marshal_msg(legacy.clone()));
    assert_eq!(load_cycle_info(&ctx, &object_api).await.current, 6);

    let mut damaged = legacy;
    damaged.push(0xc1);
    store.documents.lock().unwrap().insert(DATA_USAGE_BLOOM_NAME_PATH.into(), damaged);
    let loaded = load_cycle_info(&ctx, &object_api).await;
    assert_eq!((loaded.next, loaded.current), (7, 0));
}

#[tokio::test]
async fn absent_or_unreadable_heal_history_uses_the_initial_cycle() {
    let runtime = app().host_ports();
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let absent = read_background_heal_info(runtime, &ctx, store.clone()).await;
    assert_eq!(absent.bitrot_start_cycle, 0);

    store.documents.lock().unwrap().insert(BACKGROUND_HEAL_INFO_PATH.into(), b"{".to_vec());
    let corrupt = read_background_heal_info(runtime, &ctx, store.clone()).await;
    assert_eq!(corrupt.bitrot_start_cycle, 0);

    store.bad_reads.lock().unwrap().insert(BACKGROUND_HEAL_INFO_PATH.into());
    let unavailable = read_background_heal_info(runtime, &ctx, store).await;
    assert_eq!(unavailable.bitrot_start_cycle, 0);
}

#[tokio::test]
async fn a_single_drive_skips_heal_history_reads_and_writes() {
    let app = app();
    app.cells.rt.is_erasure_sd.store(true, Ordering::Relaxed);
    let runtime = app.host_ports();
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let info = BackgroundHealInfo { bitrot_start_cycle: 7, ..Default::default() };
    save_background_heal_info(runtime, &ctx, store.clone(), info).await;
    assert_eq!(read_background_heal_info(runtime, &ctx, store.clone()).await.bitrot_start_cycle, 0);
    assert!(store.reads.lock().unwrap().is_empty());
    assert!(store.write_paths.lock().unwrap().is_empty());
}

#[tokio::test]
async fn failed_heal_history_write_preserves_the_record() {
    let runtime = app().host_ports();
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let good = BackgroundHealInfo { bitrot_start_cycle: 7, ..Default::default() };
    save_background_heal_info(runtime, &ctx, store.clone(), good).await;
    store.bad_writes.lock().unwrap().insert(BACKGROUND_HEAL_INFO_PATH.into());
    let lost = BackgroundHealInfo { bitrot_start_cycle: 8, ..Default::default() };
    save_background_heal_info(runtime, &ctx, store.clone(), lost).await;
    assert_eq!(read_background_heal_info(runtime, &ctx, store.clone()).await.bitrot_start_cycle, 7);
    assert_eq!(store.write_paths.lock().unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn scanner_starts_from_the_persisted_cycle_after_taking_leadership() {
    let app = app();
    let store = Arc::new(ScannerObjects::default());
    let ctx = Ctx::background().child();
    let interval = Duration::from_secs(5);
    app.scanner.scanner_cycle.store(interval.as_nanos() as i64, Ordering::Relaxed);
    app.heal.heal_config.write().update(Config { bitrot: "off".into(), ..Default::default() });
    store.documents.lock().unwrap().insert(DATA_USAGE_BLOOM_NAME_PATH.into(), 7_u64.to_le_bytes().to_vec());
    let lock = new_shared_lock(ctx.clone(), store.clone(), "scanner.lock".into(),
        app.infra.shared_lock_timeout.clone());
    *app.infra.leader_lock.write() = Some(lock);
    init_data_scanner(ScannerService::of(app), ctx.clone(), store.clone());

    tokio::time::sleep(interval + Duration::from_millis(1)).await;
    assert_eq!(*store.scans.lock().unwrap(), [(7, admin_types::HEAL_NORMAL_SCAN)]);
    ctx.cancel();
    tokio::time::sleep(interval).await;
    assert_eq!(store.scans.lock().unwrap().len(), 1);
}
