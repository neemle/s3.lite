use s3lite_time::Timestamp;

#[derive(Debug, Clone, Default)]
pub struct ResyncState {
    pub resync_id: String,
    pub last_saved: Timestamp,
}
