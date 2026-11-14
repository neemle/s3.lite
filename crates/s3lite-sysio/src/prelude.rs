//! Crate-private imports shared by the ported files (replaces the root `crate::prelude` for this crate).
pub(crate) use anyhow::{anyhow, bail};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::collections::HashMap;

pub(crate) type Result<T> = std::result::Result<T, anyhow::Error>;
