
//msgp:ignore batchKeyRotationJobError
#[derive(Debug, Clone, Default)]
pub struct BatchKeyRotationJobError {
    pub description: String,
}

impl BatchKeyRotationJobError {
pub(super) fn new(description: impl Into<String>) -> Self {
        BatchKeyRotationJobError { description: description.into() }
    }

pub fn error(&self) -> String {
        self.description.clone()
    }
}

impl std::fmt::Display for BatchKeyRotationJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for BatchKeyRotationJobError {}
#[cfg(test)]
#[path = "batch_key_rotation_job_error_tests.rs"]
mod batch_key_rotation_job_error_tests;
