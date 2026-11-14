//! Shared imports for every moved file (the gostd subset of the root prelude: std/anyhow/GoTime lines and
//! the trait imports that only depend on this crate).
pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub use bytes::Bytes;
pub use serde::{Serialize, Deserialize};
pub use anyhow::{anyhow, bail, Result as AResult};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
// Go `time.Time` methods (IsZero, After, UTC, Format, ...) on `crate::domain::kernel::gotime::Time`.
pub use crate::vendor::time::GoTime;
// base64 engine encode/decode methods in scope everywhere.
pub use base64::Engine as _;
// Go `time.Duration` methods (Seconds, Milliseconds, ...) on std/chrono durations.
pub use crate::vendor::time::GoDuration;
