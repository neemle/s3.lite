use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{Endpoint, StorageError};
use std::collections::HashMap;
use std::sync::{Mutex, atomic::AtomicUsize};

#[derive(Default)]
pub(crate) struct MemoryDrive {
    pub(crate) endpoint: Endpoint,
    pub(crate) files: Mutex<HashMap<(String, String), Vec<u8>>>,
    pub(crate) volumes: Mutex<HashMap<String, Timestamp>>,
    pub(crate) closes: AtomicUsize,
    pub(crate) refuses_volume_creation: std::sync::atomic::AtomicBool,
    pub(crate) disk_id_read_error: Mutex<Option<StorageError>>,
    pub(crate) file_read_error: Mutex<Option<StorageError>>,
    pub(crate) volume_list_error: Mutex<Option<StorageError>>,
    pub(crate) directory_list_error: Mutex<Option<StorageError>>,
    pub(crate) tracker: Mutex<Option<HealingTracker>>,
    pub(crate) online_samples: Mutex<std::collections::VecDeque<bool>>,
    pub(crate) disk_id: Mutex<String>,
}

impl MemoryDrive {
    pub(crate) fn with_endpoint(endpoint: Endpoint) -> Self {
        Self { endpoint, ..Default::default() }
    }
}
