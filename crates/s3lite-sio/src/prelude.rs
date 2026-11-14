//! Crate-private shorthand shared by the module files (replaces the monolith's `crate::prelude`).
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::sync::Arc;

/// Public functions return `anyhow::Result`; a [`crate::SioError`] is the root cause of every
/// format error and can be recovered with `downcast_ref`.
pub(crate) type Result<T> = anyhow::Result<T>;
