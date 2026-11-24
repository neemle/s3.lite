use std::sync::Arc;

pub(super) type CloseFn = Arc<dyn Fn(reqwest::Response) + Send + Sync>;
