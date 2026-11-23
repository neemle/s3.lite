use crate::prelude::Error;

/// Sink that routes the "log once" messages of this module to the process logger. The logger sits above this crate
/// in the dependency graph, so the root installs it at start-up (`bootstrap::init_all`).
pub(crate) type LogOnceFn = fn(err: Error, id: &str);
