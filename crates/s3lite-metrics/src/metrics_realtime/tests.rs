//! The pieces of the realtime metrics that do not need a running node: which host a report is for, what a drive reports
//! and how a host that cannot tell its CPU times is recorded.

use super::*;

mod local_realtime_reports;
mod node_remote_reports;

use crate::cmd::{
    AppState, CollectMetricsOpts, RealtimeMetricGroups, RealtimeMetrics,
    collect_local_disks_metrics,
};
use std::collections::{HashMap, HashSet};
use s3lite_admin_types as admin_types;
use anyhow::anyhow;
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn collector<'a>(app: &'a AppState, options: &'a CollectMetricsOpts) -> LocalCollector<'a> {
    LocalCollector { app, options, host_name: "node-1:9000".to_string(), report: RealtimeMetrics::default() }
}

fn drive(state: &str) -> admin_types::Disk {
    let counters = admin_types::DiskMetrics {
        api_calls: HashMap::from([("ReadFile".to_string(), 12), ("DeleteFile".to_string(), 0)]),
        last_minute: HashMap::from([
            ("ReadFile".to_string(), admin_types::TimedAction { count: 3, acc_time: 900, ..Default::default() }),
            ("DeleteFile".to_string(), admin_types::TimedAction::default()),
        ]),
        ..Default::default()
    };
    admin_types::Disk { endpoint: "/mnt/d1".to_string(), state: state.to_string(), healing: true, metrics: Some(counters), major: u32::MAX, minor: u32::MAX, ..Default::default() }
}
