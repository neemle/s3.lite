use super::{HttpListener, TCPOptions, new_http_listener};
use crate::prelude::Error;
use s3lite_ctx::Ctx;
use std::sync::Arc;

#[async_trait::async_trait]
pub trait ListenerFactory: Sync {
    /// Returns one error slot per address. A listener is returned when at least one address bound.
    async fn listen(
        &self,
        ctx: &Ctx,
        addresses: &[String],
        options: TCPOptions,
    ) -> (Option<Arc<HttpListener>>, Vec<Option<Error>>);
}

pub struct TcpListenerFactory;

#[async_trait::async_trait]
impl ListenerFactory for TcpListenerFactory {
    async fn listen(
        &self,
        ctx: &Ctx,
        addresses: &[String],
        options: TCPOptions,
    ) -> (Option<Arc<HttpListener>>, Vec<Option<Error>>) {
        new_http_listener(ctx.to_token(), addresses, options).await
    }
}

#[cfg(test)]
#[path = "listener_factory_tests.rs"]
mod tests;
