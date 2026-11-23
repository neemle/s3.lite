use std::sync::{Arc, Mutex};

pub(super) type CallLog<T> = Arc<Mutex<Vec<T>>>;
