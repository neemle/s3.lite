//! `ScannerService`: what the data scanner reads from the process, as explicit handles instead of process-wide reads.
//!
//! The scanner runs on the drives of every node but takes the cluster-wide leader lock first, so only one runs per
//! cluster. It counts, times and throttles itself through the scanner state (metrics, sleeper, excess limits) and looks
//! for work to heal through the heal state (the background heal sequence). A service value is two references into the
//! process state and one into the leader lock slot, so it is `Copy`; the entry points ([`initDataScanner`],
//! `xlStorageNSScanner`) build it once with [`ScannerService::of`] and hand it down.
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::RootXlStorageHost;
use s3lite_service_core::cmd::ScannerMetric::ScannerMetricYield;
use s3lite_service_core::cmd::SharedLock;
use s3lite_service_core::cmd::SleeperWait;
use s3lite_ctx::Ctx;
use std::time::Duration;

/// The handles of the data scanner (see the module comment).
#[derive(Clone, Copy)]
pub struct ScannerService {
    /// Counters, metrics, sleepers and limits of the scanner (`AppState::scanner`).
    pub scanner: &'static ScannerState,
    /// The background heal state the scanner queues heal work on (`AppState::heal`).
    pub heal: &'static HealState,
    /// The cluster-wide leader lock slot (`InfraState::leader_lock`), read when a scan run starts.
    pub leader_lock: &'static Svc<SharedLock>,
    /// The host of the local drives, for the directory reads of the scan.
    pub host: RootXlStorageHost,
    /// The topology and mode flags of the node (erasure mode, node name, host).
    pub rt: &'static RuntimeState,
    /// The trace bus the scan publishes to.
    pub tele: &'static TeleState,
    /// The process state, for the lifecycle, versioning and event contexts the scan acts through.
    pub app: &'static AppState,
}

impl ScannerService {
    /// The service over a process state.
    pub fn of(app: &'static AppState) -> Self {
        Self { scanner: &app.scanner, heal: &app.heal, leader_lock: &app.infra.leader_lock,
            host: RootXlStorageHost::of(app), rt: &app.rt, tele: &app.tele, app }
    }

    /// Sleeps `base` times the scanner sleeper factor and records the time the scanner yielded.
    pub async fn sleep(&self, ctx: &Ctx, base: Duration) {
        if let Some(yielded) = self.scanner.scanner_sleeper.sleep(ctx, base).await {
            self.scanner.scanner_metrics.inc_time(ScannerMetricYield, yielded);
        }
    }

    /// Starts a scanner sleeper timer; awaiting the returned future sleeps for the time elapsed since the start and
    /// records the time the scanner yielded.
    pub fn timer(&self, ctx: &Ctx) -> SleeperWait {
        let wait = self.scanner.scanner_sleeper.timer(ctx);
        let scanner = self.scanner;
        Box::pin(async move {
            let yielded = wait.await;
            if let Some(yielded) = yielded {
                scanner.scanner_metrics.inc_time(ScannerMetricYield, yielded);
            }
            yielded
        })
    }
}
