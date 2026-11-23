
// pkg/workers

pub(crate) const LOG_SUBSYS: &str = "notify";

// The maximum allowed number of concurrent Send() calls to all configured notifications targets
pub(crate) const MAX_CONCURRENT_ASYNC_SEND: usize = 50000;
