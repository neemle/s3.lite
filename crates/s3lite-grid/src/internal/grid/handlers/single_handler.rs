use s3lite_ctx::Ctx;
use crate::internal::grid::msg::HandlerID;
use crate::internal::grid::types::{MSS, NoPayload, Recycler, URLValues};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use crate::internal::grid::connection::grid_log_once_if;
use crate::internal::grid::grid::ERR_DISCONNECTED;
use crate::internal::grid::manager::Manager;
use crate::internal::grid::trace::TraceParam;
use s3lite_types::cmd::byte_pool::{get_byte_buffer_cap, put_byte_buffer};
use crate::internal::grid::Bytes;
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::bpool;
use std::any::Any;
use crate::internal::grid::stream::Stream;
use crate::internal::grid::handlers::remote_err::RemoteErr;
use crate::internal::grid::handlers::remote_err_2::with_trace_param;
use crate::internal::grid::handlers::round_tripper::RoundTripper;
use crate::internal::grid::handlers::requester::Requester;

// SingleHandler is a type safe handler for single roundtrip requests.
pub struct SingleHandler<Req: RoundTripper, Resp: RoundTripper> {
    pub id: HandlerID,
    pub shared_resp: bool,
    pub call_reuse_req: bool,
    pub ignore_nil_conn: bool,

    pub new_req: Arc<dyn Fn() -> Req + Send + Sync>,
    pub new_resp: Arc<dyn Fn() -> Resp + Send + Sync>,

    pub recycle_req: Arc<dyn Fn(Req) + Send + Sync>,
    pub recycle_resp: Arc<dyn Fn(Resp) + Send + Sync>,
}

impl<Req: RoundTripper, Resp: RoundTripper> Clone for SingleHandler<Req, Resp> {
    fn clone(&self) -> Self {
        SingleHandler {
            id: self.id,
            shared_resp: self.shared_resp,
            call_reuse_req: self.call_reuse_req,
            ignore_nil_conn: self.ignore_nil_conn,
            new_req: self.new_req.clone(),
            new_resp: self.new_resp.clone(),
            recycle_req: self.recycle_req.clone(),
            recycle_resp: self.recycle_resp.clone(),
        }
    }
}

impl<Req: RoundTripper, Resp: RoundTripper> SingleHandler<Req, Resp> {
// PutResponse will accept a response for reuse.
    // This can be used by a caller to recycle a response after receiving it from a Call.
    pub fn put_response(&self, response: Resp) {
        (self.recycle_resp)(response)
    }

// AllowCallRequestPool indicates it is safe to reuse the request
    // on the client side, meaning the request is recycled/pooled when a request is sent.
    // CAREFUL: This should only be used when there are no pointers, slices that aren't freshly constructed.
    pub fn allow_call_request_pool(mut self, allow: bool) -> Self {
        self.call_reuse_req = allow;
        self
    }

// IgnoreNilConn will ignore nil connections when calling.
    // This will make Call return nil instead of ErrDisconnected when the connection is nil.
    // This may only be set ONCE before use.
    pub fn ignore_nil_conn(mut self) -> Self {
        if self.ignore_nil_conn {
            grid_log_once_if(&Ctx::background(), &anyhow!("{}: IgnoreNilConn called twice", self.id.string()), &format!("{}{}", self.id.string(), "IgnoreNilConn"));
        }
        self.ignore_nil_conn = true;
        self
    }

// WithSharedResponse indicates it is unsafe to reuse the response
    // when it has been returned on a handler.
    // This will disable automatic response recycling/pooling.
    // Typically this is used when the response sharing part of its data structure.
    pub fn with_shared_response(mut self) -> Self {
        self.shared_resp = true;
        self
    }

// NewResponse creates a new response.
    // Handlers can use this to create a reusable response.
    // The response may be reused, so caller should clear any fields.
    pub fn new_response(&self) -> Resp {
        (self.new_resp)()
    }

// NewRequest creates a new request.
    // Handlers can use this to create a reusable request.
    // The request may be reused, so caller should clear any fields.
    pub fn new_request(&self) -> Req {
        (self.new_req)()
    }

// Register a handler for a Req -> Resp roundtrip.
    // Requests are automatically recycled.
    pub fn register_handler(&self, manager: &Manager, handle: Arc<dyn Fn(&mut Req) -> (Resp, Option<RemoteErr>) + Send + Sync>, subroute: &[&str]) -> Result<()> {
        // (Go: h.newReq == nil / h.newResp == nil checks; always set in Rust)
        let handler = self.clone();
        manager.register_single_handler(self.id, Arc::new(move |payload: Vec<u8>| handler.serve(&handle, payload)), subroute)
    }

// Unmarshals the request, runs the handler on it and marshals its response.
    fn serve(
        &self,
        handle: &Arc<dyn Fn(&mut Req) -> (Resp, Option<RemoteErr>) + Send + Sync>,
        mut payload: Vec<u8>,
    ) -> (Option<Vec<u8>>, Option<RemoteErr>) {
        let mut request = self.new_request();
        let error = request.unmarshal_msg(&payload).map(|_| ());
        if let Err(error) = error {
            put_byte_buffer(payload);
            let remote_error = RemoteErr(error.to_string());
            return (None, Some(remote_error));
        }
        let (response, rerr) = handle(&mut request);
        (self.recycle_req)(request);

        if let Some(rerr) = rerr {
            put_byte_buffer(payload);
            return (None, Some(rerr));
        }
        payload.truncate(0);
        let res = response.marshal_msg(payload);
        if !self.shared_resp {
            self.put_response(response);
        }
        match res {
            Err(error) => {
                let remote_error = RemoteErr(error.to_string());
                (None, Some(remote_error))
            }
            Ok(payload) => (Some(payload), None),
        }
    }

// Call the remote with the request and return the response.
    // The response should be returned with PutResponse when no error.
    // If no deadline is set, a 1-minute deadline is added.
    pub async fn call(&self, ctx: Ctx, requester: Option<&dyn Requester>, req: Req) -> Result<Resp>
    where
        Resp: Default,
    {
        let Some(requester) = requester else {
            if self.ignore_nil_conn {
                return Ok(Resp::default());
            }
            return Err(ERR_DISCONNECTED.clone().into());
        };
        let payload = req.marshal_msg(get_byte_buffer_cap(req.msgsize()))?;
        let ctx = with_trace_param(ctx, &req);
        // defer h.recycleReq(req) when callReuseReq (done below after Request returns)
        let res = requester.request(ctx, self.id, &payload).await;
        put_byte_buffer(payload);
        if self.call_reuse_req {
            (self.recycle_req)(req);
        }
        let res = res?;
        let mut response = self.new_response();
        let error = response.unmarshal_msg(&res).map(|_| ());
        put_byte_buffer(res); // defer PutByteBuffer(res)
        if let Err(error) = error {
            self.put_response(response);
            return Err(error);
        }
        Ok(response)
    }
}
