//! Shared imports for every moved file (the admin_types subset of the former monolith prelude: std / anyhow /
//! serde / base64 and the Go `time` method traits).
#![expect(unused_imports, reason = "shorthand module: each file uses a subset")]
pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub use bytes::Bytes;
pub use serde::{Serialize, Deserialize};
pub use anyhow::{anyhow, bail, Result as AResult};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
// Go `time.Time` methods (IsZero, After, UTC, Format, ...) on `s3lite_time::Timestamp`.
// base64 engine encode/decode methods in scope everywhere.
pub use base64::Engine as _;
// Go `time.Duration` methods (Seconds, Milliseconds, ...) on std/chrono durations.
