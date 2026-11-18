//! Crate-private shorthand shared by the module files (the auth subset of the former monolith
//! prelude: std / anyhow / serde / base64 and the Go `time` method traits).
pub use anyhow::{anyhow, bail};
pub use base64::Engine as _;
pub use serde::{Deserialize, Serialize};
pub use std::collections::HashMap;
pub use std::sync::Arc;
pub use std::time::{Duration, SystemTime};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
