
#[derive(Debug, Clone, Copy, Default, thiserror::Error)]
#[error("replication resync canceled")]
pub struct ErrResyncCanceled;
