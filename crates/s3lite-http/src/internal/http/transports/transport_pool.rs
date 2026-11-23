use std::sync::Arc;
use crate::internal::http::transports::pool_inner::PoolInner;

#[derive(Default)]
pub(super) struct TransportPool(pub(super) std::sync::Mutex<Option<Arc<PoolInner>>>);
