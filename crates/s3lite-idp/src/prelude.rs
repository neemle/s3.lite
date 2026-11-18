//! Shared imports for every file of the crate.
pub use std::collections::HashMap;
pub use std::sync::Arc;
pub use std::time::Duration;
pub use serde::{Serialize, Deserialize};
pub use anyhow::anyhow;
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
