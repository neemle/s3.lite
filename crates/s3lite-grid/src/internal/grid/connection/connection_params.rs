use crate::internal::grid::grid::ConnDialer;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use crate::internal::grid::manager::AuthFn;
use std::time::Duration;
use crate::internal::pubsub;

pub(crate) struct ConnectionParams {
    pub ctx: Ctx,
    pub id: uuid::Uuid,
    pub local: String,
    pub remote: String,
    pub handlers: Arc<parking_lot::RwLock<super::super::handlers::Handlers>>,
    pub incoming_bytes: Option<Arc<dyn Fn(i64) + Send + Sync>>, // Record incoming bytes.
    pub outgoing_bytes: Option<Arc<dyn Fn(i64) + Send + Sync>>, // Record outgoing bytes.
    pub publisher: Option<Arc<pubsub::PubSub<crate::admin_types::TraceInfo, crate::admin_types::TraceType>>>,
    pub dialer: ConnDialer,
    pub auth_fn: AuthFn,

    pub block_connect: Option<tokio::sync::watch::Receiver<bool>>,

    // Deadline of a single request that carries none (defaultSingleRequestTimeout when None).
    pub single_request_timeout: Option<Duration>,
}
