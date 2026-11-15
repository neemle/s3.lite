//! Crate-private shorthand shared by the module files (the s3select subset of the former monolith prelude:
//! std / anyhow / serde / base64 and the Go `time` method traits).
#![allow(unused_imports)]
pub use anyhow::{anyhow, bail, Result as AResult};
pub use base64::Engine as _;
pub use bytes::Bytes;
pub use s3lite_gostd::vendor::time::{GoDuration, GoTime};
pub use serde::{Deserialize, Serialize};
pub use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
