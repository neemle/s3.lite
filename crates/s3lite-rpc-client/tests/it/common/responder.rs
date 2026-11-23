use std::sync::Arc;
use crate::common::seen::Seen;
use crate::common::reply::Reply;

pub(super) type Responder = Arc<dyn Fn(&Seen) -> Reply + Send + Sync>;
