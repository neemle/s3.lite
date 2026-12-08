//! Shared imports for every moved file (the sink subset of the root prelude: std/anyhow/GoTime lines plus the two trait
//! imports that belong to the logger crate).
#![expect(unused_imports, reason = "shorthand module: each file uses a subset")]
pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub use bytes::Bytes;
pub use serde::{Serialize, Deserialize};
pub use anyhow::{anyhow, bail, Result as AResult};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
pub use base64::Engine as _;
// internal/store Store trait (Open / Put / Get / Del ...) methods in scope everywhere.
pub use s3lite_logger::internal::store::Store as _;
// logger::GetReqInfo(ctx).SetTags(..) / AppendTags(..) on the Option<Arc<ReqInfo>> pointer.
pub use s3lite_logger::internal::logger::ReqInfoPtr as _;
