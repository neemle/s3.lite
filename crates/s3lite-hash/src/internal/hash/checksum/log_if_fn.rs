use crate::prelude::Error;

/// Sink for internal errors of this crate. The logger sits at the same rank, so the root installs it with
/// [`SetLogIfHook`] during start-up.
pub(crate) type LogIfFn = fn(Error);
