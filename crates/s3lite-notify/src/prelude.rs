//! Shared imports for every moved file (the notify subset of the root prelude).
#![allow(unused_imports)]
pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub use bytes::Bytes;
pub use serde::{Serialize, Deserialize};
pub use anyhow::{anyhow, bail, Result as AResult};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
pub use s3lite_gostd::vendor::time::GoTime;
pub use base64::Engine as _;
pub use s3lite_logger::internal::store::Store as _;
pub use s3lite_logger::internal::logger::ReqInfoPtr as _;
pub use s3lite_gostd::vendor::time::GoDuration;
