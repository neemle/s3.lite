use std::sync::Arc;
use std::time::Duration;

pub(super) type BatchRandomWait = Arc<dyn Fn() -> Duration + Send + Sync>;
