
//msgp:ignore batchExpireJobError
#[derive(Clone, Debug, Default)]
pub struct BatchExpireJobError {
    pub description: String,
}

impl BatchExpireJobError {
pub(super) fn new(description: impl Into<String>) -> Self {
        BatchExpireJobError { description: description.into() }
    }

pub fn error(&self) -> String {
        self.description.clone()
    }
}

impl std::fmt::Display for BatchExpireJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for BatchExpireJobError {}
#[cfg(test)]
#[path = "batch_expire_job_error_tests.rs"]
mod batch_expire_job_error_tests;
