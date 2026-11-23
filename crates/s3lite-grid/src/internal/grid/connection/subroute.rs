use crate::internal::grid::connection::into_err::IntoErr;
use crate::prelude::Result;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use crate::internal::grid::handlers::{
    GridCtxError, Requester, Streamer, SubHandlerID,
    make_sub_handler_id, make_zero_sub_handler_id,
};
use crate::internal::grid::msg::HandlerID;
use crate::internal::grid::muxclient::MuxClient;
use crate::internal::grid::trace::Tracer;
use crate::internal::grid::errors::MuxProtoError;
use crate::internal::grid::stream::Stream;
use crate::internal::grid::connection::err_disconnected;
use crate::internal::grid::connection::Connection;
use crate::internal::grid::connection::STATE_CONNECTED;

// Subroute is a connection subroute that can be used to route to a specific handler with the same handler ID.
pub struct Subroute {
    pub connection: Arc<Connection>, // embedded *Connection
    pub trace: Option<Arc<Tracer>>,
    pub route: String,
    pub sub_id: SubHandlerID,
}

impl std::ops::Deref for Subroute {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.connection
    }
}

impl Subroute {
// Subroute adds a subroute to the subroute.
    // The subroutes are combined with '/'.
    pub fn subroute(&self, text: &str) -> Subroute {
        let route = [self.route.as_str(), text].join("/");
        Subroute {
            connection: self.connection.clone(),
            sub_id: make_sub_handler_id(HandlerID(0), &route),
            trace: self.trace.as_ref().map(|tracer| Tracer::subroute(tracer, &route)),
            route,
        }
    }
}

impl Subroute {
// newMuxClient returns a mux client for manual use.
    pub fn new_mux_client(&self, ctx: Ctx) -> Result<Arc<MuxClient>> {
        let cl = self.connection.new_mux_client(ctx)?;
        *cl.subroute.lock() = Some(self.sub_id);
        Ok(cl)
    }
}

impl Subroute {
// Request allows to do a single remote request.
    // 'req' will not be used after the call and caller can reuse.
    // If no deadline is set on ctx, a 1-minute deadline will be added.
    pub(crate) async fn request(&self, ctx: Ctx, handler_id: HandlerID, req: &[u8]) -> Result<Vec<u8>> {
        if !handler_id.valid() {
            return Err(MuxProtoError::UnknownHandler.to_string().into_err());
        }
        if self.state() != STATE_CONNECTED {
            return Err(err_disconnected());
        }
        // Create mux client and call.
        let client = self.new_mux_client(ctx.clone())?;
        *client.subroute.lock() = Some(self.sub_id);
        let res = client.trace_roundtrip(&ctx, self.trace.clone(), handler_id, req.to_vec()).await;
        client.cancel_fn.cancel_with_cause(Some(GridCtxError::Canceled.to_string().into_err()));
        self.outgoing.delete(&client.mux_id.load(Ordering::SeqCst));
        res
    }
}

#[async_trait::async_trait]
impl Requester for Subroute {
    async fn request(&self, ctx: Ctx, handler_id: HandlerID, req: &[u8]) -> Result<Vec<u8>> {
        Subroute::request(self, ctx, handler_id, req).await
    }
}

impl Subroute {
// NewStream creates a new stream.
    // Initial payload can be reused by the caller.
    pub async fn new_stream(&self, ctx: Ctx, handler_id: HandlerID, payload: &[u8]) -> Result<Stream> {
        if !handler_id.valid() {
            return Err(MuxProtoError::UnknownHandler.to_string().into_err());
        }
        if self.state() != STATE_CONNECTED {
            return Err(err_disconnected());
        }
        let handler = self.handlers.read().sub_streams.get(&make_zero_sub_handler_id(handler_id)).cloned();
        let Some(handler) = handler else {
            return Err(MuxProtoError::UnknownHandler.to_string().into_err());
        };

        let cl = self.new_mux_client(ctx)?;
        *cl.subroute.lock() = Some(self.sub_id);

        cl.request_stream(handler_id, payload, handler.out_capacity).await
    }
}

#[async_trait::async_trait]
impl Streamer for Subroute {
    async fn new_stream(&self, ctx: Ctx, handler_id: HandlerID, payload: &[u8]) -> Result<Stream> {
        Subroute::new_stream(self, ctx, handler_id, payload).await
    }
}
