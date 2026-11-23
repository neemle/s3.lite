use std::time::Duration;

// How long the locality discovery of the pool endpoints waits between two passes in an orchestrated deployment.
pub(super) const LOCALITY_RETRY_PERIOD: Duration = Duration::from_secs(1);
