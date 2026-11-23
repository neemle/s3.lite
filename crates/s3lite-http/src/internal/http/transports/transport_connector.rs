use crate::prelude::{Error, Result};
use std::sync::Arc;
use futures::future::BoxFuture;
use futures::FutureExt;
use crate::internal::http::transports::TransportConn;
use crate::internal::http::transports::transport_conn_settings::TransportConnSettings;

#[derive(Clone)]
pub(crate) struct TransportConnector(pub(super) Arc<TransportConnSettings>);

impl tower::Service<http::Uri> for TransportConnector {
    type Response = TransportConn;
    type Error = Error;
    type Future = BoxFuture<'static, Result<TransportConn>>;

    fn poll_ready(&mut self, _: &mut std::task::Context<'_>) -> std::task::Poll<std::result::Result<(), Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: http::Uri) -> Self::Future {
        let transport = self.0.clone();
        async move { transport.connect(uri).await }.boxed()
    }
}
