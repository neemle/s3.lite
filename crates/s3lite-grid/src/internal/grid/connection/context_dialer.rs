use crate::internal::grid::grid::NetConn;
use crate::prelude::Result;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;

// ContextDialer is a dialer that can be used to dial a remote.
#[derive(Clone)]
pub struct ContextDialer(pub Arc<dyn Fn(Ctx, String, String) -> BoxFuture<'static, Result<NetConn>> + Send + Sync>);

impl ContextDialer {
// DialContext implements the Dialer interface.
    pub async fn dial_context(&self, ctx: Ctx, network: String, address: String) -> Result<NetConn> {
        (self.0)(ctx, network, address).await
    }
}
