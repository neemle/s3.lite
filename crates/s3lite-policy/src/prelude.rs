//! Shared imports for every moved file (std/anyhow lines of the root prelude; this crate needs none of the
//! trait imports of the higher layers).
#![allow(unused_imports)]
pub use std::collections::{HashMap, HashSet, BTreeMap, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub use bytes::Bytes;
pub use serde::{Serialize, Deserialize};
pub use anyhow::{anyhow, bail, Result as AResult};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
// base64 engine encode/decode methods in scope everywhere.
pub use base64::Engine as _;
