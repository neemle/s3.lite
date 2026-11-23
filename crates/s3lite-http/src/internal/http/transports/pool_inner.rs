use std::sync::Arc;
use crate::internal::http::transports::hyper_client::HyperClient;

pub(super) struct PoolInner {
    pub(super) client: HyperClient,
    pub(super) proxy: Option<Arc<hyper_util::client::proxy::matcher::Matcher>>,
}
