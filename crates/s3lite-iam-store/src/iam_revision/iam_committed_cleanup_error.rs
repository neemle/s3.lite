use crate::prelude::*;

// The authoritative revocation is durable even if dependent cleanup fails.
// Callers must publish it to sibling caches before returning the error.
#[derive(Debug)]
pub struct IamCommittedCleanupError {
    pub err: Error,
    pub retained: bool,
}

impl IamCommittedCleanupError {
    pub fn error(&self) -> String {
        "IAM revocation committed; cleanup failed: ".to_string() + &self.err.to_string()
    }
}

impl std::fmt::Display for IamCommittedCleanupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for IamCommittedCleanupError {}
