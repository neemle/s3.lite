use crate::internal::grid::manager::HttpHandlerFunc;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) type Routes = Arc<parking_lot::Mutex<HashMap<String, HttpHandlerFunc>>>;
