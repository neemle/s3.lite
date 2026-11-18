//! Facade: moved to the crate `s3lite-xl-storage` (W4); the old `cmd` path keeps resolving.
pub use s3lite_xl_storage::cmd::xl_storage_disk_id_check::*;

// scannerTrace builds the trace record of one scanner call. It names `scannerMetric` (the data scanner's vocabulary) and so
// stays in the root crate; the drive crate only builds the storage and OS traces.
use super::*;
use crate::prelude::*;
use crate::admin_types;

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
