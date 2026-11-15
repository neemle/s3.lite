//! Shared imports for every moved file (the crypto subset of the root prelude). The `Type as _` import makes the
//! `SSEC` / `S3` / `S3KMS` trait methods (`IsRequested`, `IsEncrypted`, `String`) visible everywhere in the crate.
#![allow(unused_imports)]
pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub use bytes::Bytes;
pub use serde::{Serialize, Deserialize};
pub use anyhow::{anyhow, bail, Result as AResult};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
// Go `time.Time` methods (IsZero, After, UTC, Format, ...) on `crate::domain::kernel::gotime::Time`.
pub use s3lite_gostd::vendor::time::GoTime;
// Go `time.Duration` methods (Seconds, Milliseconds, ...) on std/chrono durations.
pub use s3lite_gostd::vendor::time::GoDuration;
// crypto::Type (SSEC / S3 / S3KMS: IsRequested, IsEncrypted, String) trait methods in scope everywhere.
pub use crate::internal::crypto::Type as _;
// base64 engine encode/decode methods in scope everywhere.
pub use base64::Engine as _;
// logger::GetReqInfo(ctx).SetTags(..) / AppendTags(..) on the Option<Arc<ReqInfo>> pointer.
pub use s3lite_logger::internal::logger::ReqInfoPtr as _;
