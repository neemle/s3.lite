//! Items lowered out of `cmd/xl_storage_disk_id_check` so that the crates form a DAG (services split, phase A).

use std::time::Duration;
use std::collections::HashMap;
use crate::cmd::ScannerMetric;
use s3lite_admin_types as admin_types;

pub(crate) fn scanner_trace(metric: ScannerMetric, start_time: std::time::SystemTime, duration: Duration, path: &str, custom: HashMap<String, String>) -> admin_types::TraceInfo {
    admin_types::TraceInfo {
        trace_type: admin_types::TRACE_SCANNER,
        time: start_time.into(),
        node_name: String::new(),
        func_name: "scanner.".to_string() + &metric.string(),
        duration: duration,
        path: path.to_string(),
        custom: custom,
        ..Default::default()
    }
}
