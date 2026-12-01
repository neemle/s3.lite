//! Items lowered out of `cmd/scanner_service` so that the crates form a DAG (services split, phase A).

use crate::cmd::HostPorts;
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_state::Svc;
use crate::cmd::TeleState;
use crate::cmd::HealState;
use crate::cmd::ScannerState;
use crate::cmd::AppState;
use crate::cmd::ScannerMetric;
use crate::cmd::ScannerMetric::ScannerMetricYield;
use std::collections::HashMap;
use crate::cmd::SharedLock;
use crate::cmd::SleeperWait;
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
    pub host: &'static Svc<dyn XlStorageHost>,
    /// The topology and mode flags of the node (erasure mode, node name, host).
    pub rt: HostPorts<'static>,
    /// The facts of the node the scan reads (erasure mode, node name, host) as the narrow ports.
    pub node: &'static dyn s3lite_ports::hubs::node::NodeFacts,
    /// The trace bus the scan publishes to.
    pub tele: &'static TeleState,
    /// The process state, for the lifecycle, versioning and event contexts the scan acts through.
    pub app: &'static AppState,
}

impl ScannerService {
    /// The service over a process state.
    pub fn of(app: &'static AppState) -> Self {
        Self { scanner: &app.scanner, heal: &app.heal, leader_lock: &app.infra.leader_lock,
            host: &app.infra.xl_host, rt: app.host_ports(), node: app.host_ports().node, tele: &app.tele, app }
    }

    /// Times and traces one scanner action (`ScannerMetrics::log` over the trace bus and the node of this service).
    pub fn log_metric<'a>(&'a self, metric: ScannerMetric, paths: &[&str]) -> Box<dyn FnOnce(HashMap<String, String>) + Send + 'a> {
        self.scanner.scanner_metrics.log(self.rt, &self.tele.trace, metric, paths)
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

#[cfg(test)]
#[path = "cmd_scanner_service_tests.rs"]
mod cmd_scanner_service_tests;
