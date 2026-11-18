//! Facade: moved to the crate `s3lite-xl-storage` (W4); the old `cmd` path keeps resolving.
pub use s3lite_xl_storage::cmd::xl_storage_disk_id_check::*;

// scannerTrace builds the trace record of one scanner call. It names `scannerMetric` (the data scanner's vocabulary) and so
// stays in the root crate; the drive crate only builds the storage and OS traces.
use super::*;
use crate::prelude::*;
use crate::admin_types;

pub(crate) fn scannerTrace(s: scannerMetric, startTime: std::time::SystemTime, duration: Duration, path: &str, custom: HashMap<String, String>) -> admin_types::TraceInfo {
    admin_types::TraceInfo {
        TraceType: admin_types::TraceScanner,
        Time: startTime.into(),
        NodeName: String::new(),
        FuncName: "scanner.".to_string() + &s.String(),
        Duration: duration,
        Path: path.to_string(),
        Custom: custom,
        ..Default::default()
    }
}
