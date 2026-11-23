use crate::internal::grid::connection::ContextDialer;
use crate::internal::grid::grid::NetConn;
use std::sync::Arc;
use s3lite_ctx::Ctx;

// net.Dialer: plain TCP; the dial of the grid has its own timeout.
pub struct NetDialer;

impl NetDialer {
// (*net.Dialer).DialContext as a ContextDialer
    pub fn dial_context(&self) -> ContextDialer {
        ContextDialer(Arc::new(move |_ctx: Ctx, _network: String, address: String| {
            Box::pin(async move {
                let stream = tokio::net::TcpStream::connect(address).await?;
                let connection: NetConn = Box::new(stream);
                Ok(connection)
            })
        }))
    }
}
