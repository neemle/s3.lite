
//msgp:ignore batchJobAuthzError

// batchJobAuthzError refuses a batch job, or one of its actions, for its
// submitter. It ends the job: it is persisted as the job's failure and is
// never retried.
#[derive(Clone, Debug, Default)]
pub struct BatchJobAuthzError {
    pub reason: String,
}

impl std::fmt::Display for BatchJobAuthzError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for BatchJobAuthzError {}

impl BatchJobAuthzError {
pub fn error(&self) -> String {
        self.reason.clone()
    }
}
#[cfg(test)]
#[path = "batch_job_authz_error_tests.rs"]
mod batch_job_authz_error_tests;
