use std::sync::{Arc, Mutex};

pub(super) type Seen = Arc<Mutex<Vec<(String, String, String, bool)>>>;
