use crate::cmd::*;

/// A stage of the boot that has not started: the future is lazy, nothing runs before it is awaited.
pub(super) type Stage<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = BootResult<()>> + 'a>>;
