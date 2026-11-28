use super::*;
use crate::cmd::{AppState, DATA_USAGE_OBJ_NAME_PATH};
use crate::scanner_objects_tests::ScannerObjects;
use crate::scanner_pools_tests::ScannerPools;
use s3lite_config::internal::config::heal::Config;

fn scanner(setting: &str) -> (ScannerRun, Arc<ScannerObjects>) {
    let app = Box::leak(Box::new(AppState::new()));
    app.heal.heal_config.write().update(Config { bitrot: setting.into(), ..Default::default() });
    let store = Arc::new(ScannerObjects::default());
    let run = ScannerRun {
        svc: ScannerService::of(app),
        ctx: Ctx::background().child(),
        obj_api: store.clone(),
        cycle_info: CurrentScannerCycle { next: 7, ..Default::default() },
    };
    (run, store)
}

#[tokio::test]
async fn successful_cycle_records_deep_scan_start_bloom_cycle_and_usage() {
    let (mut run, store) = scanner("on");
    run.run_cycle().await;
    tokio::task::yield_now().await;

    assert_eq!(*store.scans.lock().unwrap(), [(7, admin_types::HEAL_DEEP_SCAN)]);
    assert_eq!((run.cycle_info.current, run.cycle_info.next, run.cycle_info.cycle_completed.len()), (0, 8, 1));
    let docs = store.documents.lock().unwrap();
    assert_eq!(&docs[DATA_USAGE_BLOOM_NAME_PATH][..8], &8_u64.to_le_bytes());
    let usage: DataUsageInfo = serde_json::from_slice(&docs[DATA_USAGE_OBJ_NAME_PATH]).unwrap();
    assert_eq!(usage.objects_total_count, 3);
    let info: serde_json::Value = serde_json::from_slice(&docs[crate::cmd::BACKGROUND_HEAL_INFO_PATH]).unwrap();
    assert_eq!(info["bitrotStartCycle"], 7);
}

#[tokio::test]
async fn interrupted_cycle_keeps_the_cycle_number_for_the_next_attempt() {
    let (mut run, store) = scanner("off");
    let pools = Arc::new(ScannerPools::default());
    *run.svc.app.infra.pools.write() = Some(pools.clone());
    *store.scan_error.lock().unwrap() = true;
    run.run_cycle().await;
    assert_eq!(*store.scans.lock().unwrap(), [(7, admin_types::HEAL_NORMAL_SCAN)]);
    assert_eq!((run.cycle_info.current, run.cycle_info.next), (7, 7));
    assert_eq!(pools.sweeps.load(Ordering::SeqCst), 1);
    assert!(!store.documents.lock().unwrap().contains_key(DATA_USAGE_BLOOM_NAME_PATH));
}

#[tokio::test]
async fn a_completed_cycle_discards_the_oldest_timestamp_even_if_persistence_fails() {
    let (mut run, store) = scanner("off");
    run.cycle_info.cycle_completed = vec![Timestamp::default(); DATA_USAGE_UPDATE_DIR_CYCLES];
    store.bad_writes.lock().unwrap().insert(DATA_USAGE_BLOOM_NAME_PATH.into());
    run.run_cycle().await;
    assert_eq!(run.cycle_info.cycle_completed.len(), DATA_USAGE_UPDATE_DIR_CYCLES);
    assert_ne!(run.cycle_info.cycle_completed.last(), Some(&Timestamp::default()));
    assert!(store.write_paths.lock().unwrap().contains(&DATA_USAGE_BLOOM_NAME_PATH.to_owned()));
    assert!(!store.documents.lock().unwrap().contains_key(DATA_USAGE_BLOOM_NAME_PATH));
}

#[tokio::test]
async fn a_return_to_normal_mode_preserves_the_last_deep_scan_start() {
    let (mut run, store) = scanner("on");
    run.run_cycle().await;
    run.svc.heal.heal_config.write().update(Config { bitrot: "off".into(), ..Default::default() });
    run.run_cycle().await;
    run.run_cycle().await;
    assert_eq!(*store.scans.lock().unwrap(), [
        (7, admin_types::HEAL_DEEP_SCAN), (8, admin_types::HEAL_NORMAL_SCAN), (9, admin_types::HEAL_NORMAL_SCAN),
    ]);
    let info = read_background_heal_info(run.svc.rt, &run.ctx, store).await;
    assert_eq!(info.current_scan_mode, admin_types::HEAL_NORMAL_SCAN);
    assert_eq!(info.bitrot_start_cycle, 7);
}
