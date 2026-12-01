use std::sync::Arc;
use futures::future::BoxFuture;
use futures::FutureExt;
use crate::internal::http::transports::TransportConn;
use crate::internal::http::transports::transport_conn_settings::TransportConnSettings;

#[derive(Clone)]
pub(crate) struct TransportConnector(pub(super) Arc<TransportConnSettings>);

impl tower::Service<http::Uri> for TransportConnector {
    type Response = TransportConn;
    type Error = Box<dyn std::error::Error + Send + Sync>;
    type Future = BoxFuture<'static, Result<TransportConn, Self::Error>>;

    fn poll_ready(&mut self, _: &mut std::task::Context<'_>) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: http::Uri) -> Self::Future {
        let transport = self.0.clone();
        async move {
            // Hyper inspects the ordinary error chain. Boxing anyhow's wrapper would hide the underlying I/O type.
            transport.connect(uri).await.map_err(anyhow::Error::reallocate_into_boxed_dyn_error_without_backtrace)
        }
        .boxed()
    }
}
