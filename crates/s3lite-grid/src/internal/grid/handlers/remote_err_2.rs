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
use crate::internal::grid::handlers::sub_handler_id::SubHandlerID;
use crate::internal::grid::handlers::round_tripper::RoundTripper;
use crate::internal::grid::handlers::single_handler::SingleHandler;
use crate::internal::grid::handlers::stream_type_handler::StreamTypeHandler;

// NewRemoteErr creates a new remote error.
// The error type is not preserved.
pub fn new_remote_err(err: Option<&Error>) -> Option<RemoteErr> {
    let err = err?;
    let remote_error = RemoteErr(err.to_string());
    Some(remote_error)
}

// NewNPErr is a helper to no payload and optional remote error.
// The error type is not preserved.
pub fn new_np_err(err: Option<&Error>) -> (NoPayload, Option<RemoteErr>) {
    let Some(err) = err else { return (NoPayload::default(), None) };
    let remote_error = RemoteErr(err.to_string());
    (NoPayload::default(), Some(remote_error))
}

// NewRemoteErrString creates a new remote error from a string.
pub fn new_remote_err_string(message: &str) -> Option<RemoteErr> {
    let remote_error = RemoteErr(message.to_string());
    Some(remote_error)
}

// IsRemoteErr returns the value if the error is a RemoteErr.
pub fn is_remote_err(err: &Error) -> Option<RemoteErr> {
    for cause in err.chain() {
        if let Some(remote_error) = s3lite_errkit::find::<_, RemoteErr>(&cause) {
            return Some(remote_error.clone());
        }
    }
    None
}

pub fn make_sub_handler_id(id: HandlerID, sub_route: &str) -> SubHandlerID {
    let mut handler_id = SubHandlerID(crate::internal::hash::sha256::sum256(sub_route.as_bytes()));
    handler_id.0[0] = id.0;
    handler_id.0[1] = 0; // Reserved
    handler_id
}

pub(crate) fn make_zero_sub_handler_id(id: HandlerID) -> SubHandlerID {
    let mut bytes = [0u8; 32];
    bytes[0] = id.0;
    SubHandlerID(bytes)
}

pub(crate) fn recycle_func<RT: RoundTripper>(new_rt: Arc<dyn Fn() -> RT + Send + Sync>) -> (Arc<dyn Fn() -> RT + Send + Sync>, Arc<dyn Fn(RT) + Send + Sync>) {
    let mut r_any = new_rt();
    if r_any.as_recycler().is_some() {
        return (
            new_rt,
            Arc::new(|mut round_tripper: RT| {
                if let Some(rc) = round_tripper.as_recycler() {
                    rc.recycle();
                }
            }),
        );
    }
    let new_rt2 = new_rt.clone();
    let pool: Arc<bpool::Pool<RT>> = Arc::new(bpool::Pool {
        new: Some(Box::new(move || new_rt2())),
        ..Default::default()
    });
    let pool2 = pool.clone();
    (
        Arc::new(move || pool.get_value()),
        Arc::new(move |round_tripper: RT| {
            pool2.put(round_tripper);
        }),
    )
}

// NewSingleHandler creates a typed handler that can provide Marshal/Unmarshal.
// Use Register to register a server handler.
// Use Call to initiate a clientside call.
pub fn new_single_handler<Req: RoundTripper, Resp: RoundTripper>(handler_id: HandlerID, new_req: Arc<dyn Fn() -> Req + Send + Sync>, new_resp: Arc<dyn Fn() -> Resp + Send + Sync>) -> SingleHandler<Req, Resp> {
    let (nr, rr) = recycle_func::<Req>(new_req.clone());
    let (nrs, rrs) = recycle_func::<Resp>(new_resp);
    let mut handler = SingleHandler::<Req, Resp> {
        id: handler_id,
        shared_resp: false,
        call_reuse_req: false,
        ignore_nil_conn: false,
        new_req: nr,
        new_resp: nrs,
        recycle_req: rr,
        recycle_resp: rrs,
    };
    if new_req().as_recycler().is_some() {
        handler.call_reuse_req = true;
    }
    handler
}

// The request as trace parameter on the context of the call.
pub(super) fn with_trace_param<Req: RoundTripper>(ctx: Ctx, request: &Req) -> Ctx {
    // switch any(req).(type)
    let req_any: &dyn Any = request;
    if let Some(map) = req_any.downcast_ref::<MSS>() {
        return ctx.with_value(TraceParam::MSS(map.clone()));
    }
    if let Some(values) = req_any.downcast_ref::<URLValues>() {
        return ctx.with_value(TraceParam::URLValues(values.clone()));
    }
    if req_any.is::<NoPayload>() || req_any.is::<Bytes>() {
        // do not need to trace nopayload and bytes payload
        return ctx;
    }
    ctx.with_value(TraceParam::String(format!("type={}", std::any::type_name::<Req>())))
}

// NewStream creates a typed handler that can provide Marshal/Unmarshal.
// Use Register to register a server handler.
// Use Call to initiate a clientside call.
pub fn new_stream<Payload: RoundTripper, Resp: RoundTripper>(
    handler_id: HandlerID,
    new_payload: Arc<dyn Fn() -> Payload + Send + Sync>,
    new_resp: Arc<dyn Fn() -> Resp + Send + Sync>,
) -> StreamTypeHandler<Payload, Resp> {
    let mut resp_pool = bpool::Pool::default();
    resp_pool.new = Some(Box::new(move || new_resp()));
    StreamTypeHandler { out_capacity: 1, resp_pool: Arc::new(resp_pool), id: handler_id, new_payload, shared_response: false }
}
