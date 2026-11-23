use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;

/// Runs when a rule fires, with the real drive, before the call is refused or applied.
pub type DriveHook = Arc<dyn Fn(Arc<dyn StorageAPI>) -> futures::future::BoxFuture<'static, ()> + Send + Sync>;
