
/// Outcome of one try of a buffered request.
pub(super) enum Attempt {
    Done(reqwest::Response),
    /// retryable failure: counts as an attempt
    Retry(anyhow::Error),
    /// the server named another region for the bucket: retried without using up an attempt
    RegionLearned(anyhow::Error),
}
