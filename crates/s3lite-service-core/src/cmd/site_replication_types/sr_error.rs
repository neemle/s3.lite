use crate::cmd::*;
use crate::prelude::*;

/// SRError - wrapped error for site replication.
#[derive(Clone, Debug)]
pub struct SRError {
    pub cause: Arc<anyhow::Error>,
    pub code: APIErrorCode,
}

impl std::fmt::Display for SRError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for SRError {}

impl SRError {
    pub fn error(&self) -> String {
        self.cause.to_string()
    }
}
