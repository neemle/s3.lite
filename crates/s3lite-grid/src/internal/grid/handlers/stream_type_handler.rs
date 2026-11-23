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
use crate::internal::grid::handlers::stream_handler::StreamHandler;
use crate::internal::grid::handlers::round_tripper::RoundTripper;
use crate::internal::grid::handlers::typed_stream::TypedStream;
use crate::internal::grid::handlers::streamer::Streamer;

// StreamTypeHandler is a type safe handler for streaming requests: the caller sends a payload, the server answers with a
// stream of responses.
pub struct StreamTypeHandler<Payload: RoundTripper, Resp: RoundTripper> {
    // Override the default capacities (1)
    pub out_capacity: i32,

    pub resp_pool: Arc<bpool::Pool<Resp>>,
    pub id: HandlerID,
    pub new_payload: Arc<dyn Fn() -> Payload + Send + Sync>,
    pub shared_response: bool,
}

impl<Payload: RoundTripper, Resp: RoundTripper> Clone for StreamTypeHandler<Payload, Resp> {
    fn clone(&self) -> Self {
        StreamTypeHandler {
            out_capacity: self.out_capacity,
            resp_pool: self.resp_pool.clone(),
            id: self.id,
            new_payload: self.new_payload.clone(),
            shared_response: self.shared_response,
        }
    }
}

impl<Payload: RoundTripper, Resp: RoundTripper> StreamTypeHandler<Payload, Resp> {
// WithSharedResponse indicates it is unsafe to reuse the response.
    // Typically this is used when the response sharing part of its data structure.
    pub fn with_shared_response(mut self) -> Self {
        self.shared_response = true;
        self
    }

// PutResponse will accept a response for reuse.
    // These should be returned by the caller.
    pub fn put_response(&self, response: Resp) {
        self.resp_pool.put(response);
    }

// NewResponse creates a new response.
    // Handlers can use this to create a reusable response.
    pub fn new_response(&self) -> Resp {
        self.resp_pool.get_value()
    }

// WithOutCapacity adjusts the output capacity from the handler perspective.
    // This must be done prior to registering the handler.
    pub fn with_out_capacity(mut self, out: i32) -> Self {
        self.out_capacity = out;
        self
    }

// Register a handler that answers a payload with a stream of responses.
    // An optional subroute can be given. Multiple entries are joined with '/'.
    pub fn register(
        &self,
        manager: &Manager,
        handle: Arc<dyn Fn(Ctx, Payload, mpsc::Sender<Resp>) -> BoxFuture<'static, Option<RemoteErr>> + Send + Sync>,
        subroute: &[&str],
    ) -> Result<()> {
        let handler = self.clone();
        manager.register_streaming_handler(
            self.id,
            StreamHandler {
                handle: Arc::new(move |ctx: Ctx, payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
                    let handler = handler.clone();
                    let handle = handle.clone();
                    Box::pin(async move {
                        let payload = match handler.decode_payload(payload) {
                            Ok(payload) => payload,
                            Err(error) => return Some(error),
                        };
                        let (out_tx, out_done) = handler.spawn_output(&ctx, out);
                        let remote_err = handle(ctx, payload, out_tx).await;
                        // The sender was moved into the handler and is dropped on return: the output task ends.
                        let _ = out_done.await;
                        remote_err
                    })
                }),
                out_capacity: self.out_capacity,
                subroute: subroute.join("/"),
            },
        )
    }

// The payload the handler is called with, decoded from the request.
    fn decode_payload(&self, payload: Vec<u8>) -> std::result::Result<Payload, RemoteErr> {
        let mut decoded = (self.new_payload)();
        let error = decoded.unmarshal_msg(&payload).map(|_| ());
        put_byte_buffer(payload);
        error.map(|_| decoded).map_err(|error| RemoteErr(error.to_string()))
    }

// Encodes the responses of the handler in a task; the task ends when the handler drops the sender.
    fn spawn_output(&self, ctx: &Ctx, out: mpsc::Sender<Vec<u8>>) -> (mpsc::Sender<Resp>, tokio::task::JoinHandle<()>) {
        let (out_tx, out_rx) = mpsc::channel::<Resp>(1);
        let (ctx, handler) = (ctx.clone(), self.clone());
        let out_done = tokio::spawn(async move { handler.forward_output(ctx, out_rx, out).await });
        (out_tx, out_done)
    }

async fn forward_output(&self, ctx: Ctx, mut out_rx: mpsc::Receiver<Resp>, out: mpsc::Sender<Vec<u8>>) {
        let mut drop_output = false;
        while let Some(value) = out_rx.recv().await {
            if drop_output {
                continue;
            }
            let destination = self.encode_response(&ctx, value);
            tokio::select! {
                _ = ctx.cancelled() => {
                    drop_output = true;
                }
                result = out.send(destination) => {
                    let _ = result;
                }
            }
        }
    }

fn encode_response(&self, ctx: &Ctx, response: Resp) -> Vec<u8> {
        let destination = match response.marshal_msg(get_byte_buffer_cap(response.msgsize())) {
            Ok(bytes) => bytes,
            Err(error) => {
                grid_log_once_if(ctx, &error, &error.to_string());
                Vec::new()
            }
        };
        if !self.shared_response {
            self.put_response(response);
        }
        destination
    }
}

impl<Payload: RoundTripper, Resp: RoundTripper> StreamTypeHandler<Payload, Resp> {
// Call the remote with the payload and stream back its responses.
    pub async fn call(&self, ctx: Ctx, streamer: Option<&dyn Streamer>, payload: Payload) -> Result<TypedStream<Resp>> {
        let Some(streamer) = streamer else { return Err(ERR_DISCONNECTED.clone().into()) };
        let payload_bytes = payload.marshal_msg(get_byte_buffer_cap(payload.msgsize()))?;
        let stream = streamer.new_stream(ctx, self.id, &payload_bytes).await;
        put_byte_buffer(payload_bytes);
        let handler = self.clone();
        Ok(TypedStream { responses: stream?, new_resp: Arc::new(move || handler.new_response()) })
    }
}
