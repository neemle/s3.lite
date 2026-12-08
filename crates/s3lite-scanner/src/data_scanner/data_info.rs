use crate::cmd::{HealState, HostPorts, ObjectLayer};
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{
    BACKGROUND_HEAL_INFO_PATH, DATA_USAGE_BLOOM_NAME_PATH, HEAL_OBJECT_SELECT_PROB, ScannerService,
    bug_log_if, internal_log_if, internal_log_once_if, read_config, save_config,
};
use s3lite_etcd::cmd::ConfigError;
use s3lite_types::reloc::usage_cache::CurrentScannerCycle;
use std::time::Duration;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use rand::RngExt;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use crate::data_scanner::background_heal_info::BackgroundHealInfo;
use crate::data_scanner::scanner_run::ScannerRun;

#[cfg(test)]
#[path = "data_info_tests.rs"]
mod data_info_tests;

// initDataScanner will start the scanner in the background.
pub fn init_data_scanner(svc: ScannerService, ctx: Ctx, obj_api: Arc<dyn ObjectLayer>) {
    // Supervised: a panic inside a scanner cycle restarts the loop (the reference would crash the
    // process).
    spawn_supervised("data scanner", ctx.to_token(), move || {
        let (ctx, obj_api) = (ctx.clone(), obj_api.clone());
        async move {
            // Run the data scanner in a loop
            loop {
                run_data_scanner(svc, ctx.clone(), obj_api.clone()).await;
                // ThreadRng is !Send: never keep it across an await.
                let jitter: f64 = rand::rng().random::<f64>();
                let duration = std::cmp::max(
                    Duration::from_nanos((jitter * svc.scanner.scanner_cycle.load(Ordering::SeqCst) as f64) as u64),
                    // Make sure to sleep at least a second to avoid high CPU ticks.
                    Duration::from_secs(1),
                );
                tokio::time::sleep(duration).await;
            }
        }
    });
}

pub(crate) fn get_cycle_scan_mode(heal: &HealState, current_cycle: u64, bitrot_start_cycle: u64, bitrot_start_time: Timestamp) -> admin_types::HealScanMode {
    // time.Duration as i64 nanoseconds so -1 / 0 sentinels are preserved
    let bitrot_cycle: i64 = heal.heal_config.read().bitrot_scan_cycle();
    match bitrot_cycle {
        -1 => return admin_types::HEAL_NORMAL_SCAN,
        0 => return admin_types::HEAL_DEEP_SCAN,
        _ => {}
    }

    if current_cycle.wrapping_sub(bitrot_start_cycle) < HEAL_OBJECT_SELECT_PROB as u64 {
        return admin_types::HEAL_DEEP_SCAN;
    }

    if (Timestamp::now() - bitrot_start_time).num_nanoseconds().unwrap_or(i64::MAX) > bitrot_cycle {
        return admin_types::HEAL_DEEP_SCAN;
    }

    admin_types::HEAL_NORMAL_SCAN
}

pub(crate) async fn read_background_heal_info(runtime: HostPorts<'_>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> BackgroundHealInfo {
    if runtime.node.is_erasure_sd() {
        return BackgroundHealInfo::default();
    }

    // Get last healing information
    let buffer = match read_config(ctx, &obj_api, BACKGROUND_HEAL_INFO_PATH).await {
        Ok(bytes) => bytes,
        Err(err) => {
            if !s3lite_errkit::has(&err, &ConfigError::NotFound) {
                internal_log_once_if(ctx, err, BACKGROUND_HEAL_INFO_PATH, &[]);
            }
            return BackgroundHealInfo::default();
        }
    };
    let mut info = BackgroundHealInfo::default();
    match serde_json::from_slice::<BackgroundHealInfo>(&buffer) {
        Ok(loaded) => info = loaded,
        Err(err) => {
            bug_log_if(ctx, anyhow::Error::from(err), &[BACKGROUND_HEAL_INFO_PATH]);
        }
    }
    info
}

pub(crate) async fn save_background_heal_info(runtime: HostPorts<'_>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, info: BackgroundHealInfo) {
    if runtime.node.is_erasure_sd() {
        return;
    }

    // A record of a timestamp, a count and a scan mode: the encoder has nothing to refuse.
    let bytes = serde_json::to_vec(&info).unwrap_or_default();
    // Get last healing information
    let err = save_config(ctx, &obj_api, BACKGROUND_HEAL_INFO_PATH, &bytes).await;
    if let Err(err) = err {
        internal_log_if(ctx, err, &[]);
    }
}

// runDataScanner will start a data scanner.
// The function will block until the context is canceled.
// There should only ever be one scanner running per cluster.
pub(crate) async fn run_data_scanner(svc: ScannerService, ctx: Ctx, obj_api: Arc<dyn ObjectLayer>) {
    let ctx = svc.leader_lock.get_lock(&ctx).await;
    let cancel = ctx.clone();
    scopeguard::defer! { cancel.cancel(); }

    let cycle_info = load_cycle_info(&ctx, &obj_api).await;
    ScannerRun { svc, ctx, obj_api, cycle_info }.run().await;
}

/// Loads the current bloom cycle.
async fn load_cycle_info(ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>) -> CurrentScannerCycle {
    let mut cycle_info = CurrentScannerCycle::default();

    let buffer = read_config(ctx, obj_api, DATA_USAGE_BLOOM_NAME_PATH).await.unwrap_or_default();
    if buffer.len() >= 8 {
        cycle_info.next = u64::from_le_bytes(buffer[..8].try_into().unwrap());
    }
    if buffer.len() > 8
        && let Err(error) = cycle_info.unmarshal_msg(&buffer[8..])
    {
        bug_log_if(ctx, error, &[""]);
    }
    cycle_info
}
