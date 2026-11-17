//! Shared imports for the moved files (the subset of the root prelude this crate needs).
#![allow(unused_imports)]
pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub use bytes::Bytes;
pub use serde::{Serialize, Deserialize};
pub use anyhow::{anyhow, bail, Result as AResult};
pub use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
// Go `time.Time` / `time.Duration` methods (IsZero, After, Round, Seconds, ...) on the gostd time types.
// crypto::Type (SSEC / S3 / S3KMS: IsRequested, IsEncrypted, String) trait methods in scope everywhere.
pub use s3lite_crypto::internal::crypto::Type as _;
// base64 engine encode/decode methods in scope everywhere.
pub use base64::Engine as _;
// internal/store Store trait (Open / Put / Get / Del ...) methods in scope everywhere.
pub use s3lite_logger::internal::store::Store as _;
// logger::GetReqInfo(ctx).SetTags(..) / AppendTags(..) on the Option<Arc<ReqInfo>> pointer.
pub use s3lite_logger::internal::logger::ReqInfoPtr as _;
// hash::Reader nil-pointer method forwards (Option<Arc<Reader>>.Size() / .ActualSize()).
pub use s3lite_hash::internal::hash::ReaderPtr as _;
