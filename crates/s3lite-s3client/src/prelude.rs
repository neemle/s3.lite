//! Crate-private shorthand shared by the module files (the s3client subset of the former
//! monolith prelude: std / anyhow / serde / base64 and the Go `time` method traits).
pub use anyhow::anyhow;
pub use base64::Engine as _;
pub use bytes::Bytes;
pub use serde::{Deserialize, Serialize};
pub use std::collections::{HashMap, HashSet};
pub use std::sync::Arc;
pub use std::time::Duration;
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
