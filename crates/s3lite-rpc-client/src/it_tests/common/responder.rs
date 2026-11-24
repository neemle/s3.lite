use std::sync::Arc;
use crate::it_tests::common::seen::Seen;
use crate::it_tests::common::reply::Reply;

pub(super) type Responder = Arc<dyn Fn(&Seen) -> Reply + Send + Sync>;
