use crate::cmd::ObjectLayer;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{
    DATA_USAGE_BLOOM_NAME_PATH,
    DATA_USAGE_UPDATE_DIR_CYCLES, ScannerService, save_config, scanner_log_if, store_data_usage_in_backend,
};
use s3lite_types::reloc::usage_cache::CurrentScannerCycle;
use s3lite_types::cmd::DataUsageInfo;
use std::time::Duration;
use std::collections::HashMap;
use anyhow::{Result, anyhow};
use crate::cmd::ScannerMetric::ScannerMetricScanCycle;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use crate::data_scanner::data_info::{get_cycle_scan_mode, read_background_heal_info, save_background_heal_info};

#[cfg(test)]
#[path = "scanner_run_tests.rs"]
mod scanner_run_tests;

/// The cycles of the data scanner of the cluster.
pub(super) struct ScannerRun {
    pub(super) svc: ScannerService,
    pub(super) ctx: Ctx,
    pub(super) obj_api: Arc<dyn ObjectLayer>,
    pub(super) cycle_info: CurrentScannerCycle,
}

impl ScannerRun {
fn cycle_duration(&self) -> Duration {
        Duration::from_nanos(self.svc.scanner.scanner_cycle.load(Ordering::SeqCst) as u64)
    }

pub(super) async fn run(&mut self) {
        let ctx = self.ctx.clone();
        let mut scanner_timer = tokio::time::interval_at(tokio::time::Instant::now() + self.cycle_duration(), self.cycle_duration());
        // defer scannerTimer.Stop()
        let scanner = self.svc.scanner;
        scopeguard::defer! { scanner.scanner_metrics.set_cycle(None); }

        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = scanner_timer.tick() => {
                    // Reset the timer for next cycle.
                    // If scanner takes longer we start at once.
                    scanner_timer.reset_after(self.cycle_duration());
                    self.run_cycle().await;
                }
            }
        }
    }

async fn run_cycle(&mut self) {
        let stop_fn = self.svc.log_metric(ScannerMetricScanCycle, &[]);
        self.cycle_info.current = self.cycle_info.next;
        self.cycle_info.started = Timestamp::now();
        self.svc.scanner.scanner_metrics.set_cycle(Some(&self.cycle_info));

        let scan_mode = self.update_scan_mode().await;
        let error = self.scan(scan_mode).await;
        let mut result: HashMap<String, String> = HashMap::from([("cycle".to_string(), self.cycle_info.current.to_string())]);
        if let Err(err) = &error {
            scanner_log_if(&self.ctx, &err, &[]);
            result.insert("error".to_string(), err.to_string());
        }
        stop_fn(result);
        if error.is_ok() {
            self.store_completed_cycle().await;
        }
    }

/// The scan mode of the current cycle; the background heal info records a change of it.
    async fn update_scan_mode(&self) -> admin_types::HealScanMode {
        let heal_info = read_background_heal_info(self.svc.rt, &self.ctx, self.obj_api.clone()).await;
        let scan_mode = get_cycle_scan_mode(self.svc.heal, self.cycle_info.current, heal_info.bitrot_start_cycle, heal_info.bitrot_start_time);
        if heal_info.current_scan_mode != scan_mode {
            let mut new_heal_info = heal_info.clone();
            new_heal_info.current_scan_mode = scan_mode;
            if scan_mode == admin_types::HEAL_DEEP_SCAN {
                new_heal_info.bitrot_start_time = Timestamp::now();
                new_heal_info.bitrot_start_cycle = self.cycle_info.current;
            }
            save_background_heal_info(self.svc.rt, &self.ctx, self.obj_api.clone(), new_heal_info).await;
        }
        scan_mode
    }

/// Scans the namespace while the results are stored.
    async fn scan(&self, scan_mode: admin_types::HealScanMode) -> Result<()> {
        // Wait before starting next cycle and wait on startup.
        let (results_tx, results_rx) = mpsc::channel::<DataUsageInfo>(1);
        let (ctx, obj_api) = (self.ctx.clone(), self.obj_api.clone());
        tokio::spawn(async move { store_data_usage_in_backend(&ctx.to_token(), obj_api, results_rx).await });
        let scanned = self.obj_api.ns_scanner(&self.ctx, results_tx, self.cycle_info.current as u32, scan_mode).await;
        if let Some(pools) = self.svc.app.infra.pools.clone() {
            pools.sweep_purged_markers(&self.ctx).await;
        }
        scanned
    }

/// Stores the new cycle.
    async fn store_completed_cycle(&mut self) {
        self.cycle_info.next += 1;
        self.cycle_info.current = 0;
        self.cycle_info.cycle_completed.push(Timestamp::now());
        if self.cycle_info.cycle_completed.len() > DATA_USAGE_UPDATE_DIR_CYCLES {
            let stale = self.cycle_info.cycle_completed.len() - DATA_USAGE_UPDATE_DIR_CYCLES;
            self.cycle_info.cycle_completed = self.cycle_info.cycle_completed[stale..].to_vec();
        }
        self.svc.scanner.scanner_metrics.set_cycle(Some(&self.cycle_info));
        // Cycle for backward compat.
        let mut serialized: Vec<u8> = Vec::with_capacity(8 + self.cycle_info.msgsize());
        serialized.extend_from_slice(&self.cycle_info.next.to_le_bytes());
        serialized = self.cycle_info.marshal_msg(serialized);
        if let Err(err) = save_config(&self.ctx, &self.obj_api, DATA_USAGE_BLOOM_NAME_PATH, &serialized).await {
            scanner_log_if(&self.ctx, anyhow!("{err}, Object {DATA_USAGE_BLOOM_NAME_PATH}"), &[]);
        }
    }
}
