use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;

/// Sink that routes the "log once" messages of this module to the process logger. The logger sits above this crate
/// in the dependency graph, so the root installs it at start-up (`bootstrap::init_all`).
pub(crate) type LogOnceFn = fn(err: Error, id: &str);
