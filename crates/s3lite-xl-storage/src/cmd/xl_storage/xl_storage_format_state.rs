use s3lite_time::Timestamp;
use std::sync::Arc;

// xlStorageFormatState is the state of xlStorage guarded by its embedded sync.RWMutex.
#[derive(Default)]
pub struct XlStorageFormatState {
    pub disk_id: String,

    pub format_file_info: Option<Arc<std::fs::Metadata>>,
    pub format_legacy: bool,
    pub format_last_check: Timestamp,
    pub format_data: Vec<u8>,
}
