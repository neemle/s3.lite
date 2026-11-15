//! Shared imports for every moved file (the std/anyhow/GoTime subset of the root prelude; the trait imports of the root
//! prelude that depend on higher crates are not needed here).
#![allow(unused_imports)]
pub use anyhow::{anyhow, bail, Result as AResult};
pub use bytes::Bytes;
pub use serde::{Deserialize, Serialize};
pub use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
// Go `time.Time` methods (IsZero, After, UTC, Format, ...) on `crate::domain::kernel::gotime::Time`.
pub use s3lite_gostd::vendor::time::GoTime;
// base64 engine encode/decode methods in scope everywhere.
pub use base64::Engine as _;
// Go `time.Duration` methods (Seconds, Milliseconds, ...) on std/chrono durations.
pub use s3lite_gostd::vendor::time::GoDuration;
