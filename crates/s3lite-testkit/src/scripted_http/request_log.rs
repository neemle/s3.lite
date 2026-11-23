use std::sync::{Arc, Mutex};
use crate::scripted_http::Req;

/// The log of the requests a [`Fake`] has received, shared with the tasks that serve them.
pub(crate) type RequestLog = Arc<Mutex<Vec<Req>>>;
