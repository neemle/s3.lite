//! Crate-private shorthand shared by the module files (the ldap subset of the former monolith prelude).
pub use anyhow::{anyhow, bail, Result as AResult};
pub use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
pub use std::sync::{Arc, Mutex, RwLock};
pub use std::time::{Duration, SystemTime};
pub type Result<T> = std::result::Result<T, anyhow::Error>;
