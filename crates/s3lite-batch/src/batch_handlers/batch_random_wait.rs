use std::sync::Arc;
use std::time::Duration;

pub type BatchRandomWait = Arc<dyn Fn() -> Duration + Send + Sync>;
