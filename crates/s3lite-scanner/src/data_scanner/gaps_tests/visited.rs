use std::sync::Arc;

pub(super) type Visited = Arc<parking_lot::Mutex<Vec<String>>>;
