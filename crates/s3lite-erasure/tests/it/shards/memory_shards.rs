use std::sync::{Arc, Mutex};

pub(super) type MemoryShards = Vec<Arc<Mutex<Vec<u8>>>>;
