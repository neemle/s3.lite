//! Shared imports for every moved file (the logger subset of the root prelude: std/anyhow/GoTime lines plus the two
//! trait imports that belong to this crate).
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
// internal/store Store trait (Open / Put / Get / Del ...) methods in scope everywhere.
pub use crate::internal::store::Store as _;
// logger::GetReqInfo(ctx).SetTags(..) / AppendTags(..) on the Option<Arc<ReqInfo>> pointer.
pub use crate::internal::logger::ReqInfoPtr as _;
// Go `time.Duration` methods (Seconds, Milliseconds, ...) on std/chrono durations.
