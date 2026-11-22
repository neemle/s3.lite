//! Shared imports for every ported file. Add liberally.
pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub use bytes::Bytes;
pub use serde::{Serialize, Deserialize};
pub use anyhow::{anyhow, bail, Result as AResult};
pub use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
pub use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
// Go `time.Time` methods (IsZero, After, UTC, Format, ...) on `s3lite_time::Timestamp`.
// crypto::Type (SSEC / S3 / S3KMS: IsRequested, IsEncrypted, String) trait methods in scope everywhere.
pub use crate::internal::crypto::Type as _;
// base64 engine encode/decode methods in scope everywhere.
pub use base64::Engine as _;
// internal/store Store trait (Open / Put / Get / Del ...) methods in scope everywhere.
pub use crate::internal::store::Store as _;
// logger::GetReqInfo(ctx).SetTags(..) / AppendTags(..) on the Option<Arc<ReqInfo>> pointer.
pub use crate::internal::logger::ReqInfoPtr as _;
// hash::Reader nil-pointer method forwards (Option<Arc<Reader>>.Size() / .ActualSize()).
pub use crate::internal::hash::ReaderPtr as _;
// Go `time.Duration` methods (Seconds, Milliseconds, ...) on std/chrono durations.

/// `n` default-initialised slots, one per peer or drive (for the per-index result vectors of the fan-out calls).
pub(crate) fn default_vec<T: Default>(n: usize) -> Vec<T> {
    std::iter::repeat_with(T::default).take(n).collect()
}

#[cfg(test)]
pub mod tests;
