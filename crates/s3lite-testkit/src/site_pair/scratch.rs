use bytes::Bytes;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The objects the speed tests of a site write and read: they live in memory, the content is of no interest.
pub(super) type Scratch = Arc<Mutex<HashMap<String, Bytes>>>;
