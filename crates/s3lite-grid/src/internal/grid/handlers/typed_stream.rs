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
use crate::internal::grid::handlers::round_tripper::RoundTripper;

// TypedStream is a stream with specific types.
pub struct TypedStream<Resp: RoundTripper> {
    // responses from the remote server.
    // Channel will be closed after error or when remote closes.
    // responses *must* be read to either an error is returned or the channel is closed.
    pub responses: Stream,
    pub new_resp: Arc<dyn Fn() -> Resp + Send + Sync>,
}

impl<Resp: RoundTripper> TypedStream<Resp> {
// Results returns the results from the remote server one by one.
    // If any error is returned by the callback, the stream will be canceled.
    // If the context is canceled, the stream will be canceled.
    pub async fn results(&mut self, mut next: impl FnMut(Resp) -> Result<()> + Send) -> Result<()> {
        let new_resp = self.new_resp.clone();
        self.responses
            .results(move |bytes: Vec<u8>| -> Result<()> {
                let mut response = new_resp();
                response.unmarshal_msg(&bytes)?;
                next(response)
            })
            .await
    }

// ResultsAsync is Results with an async per-response callback.
    pub async fn results_async<Fut: std::future::Future<Output = Result<()>> + Send>(&mut self, mut next: impl FnMut(Resp) -> Fut + Send) -> Result<()> {
        let new_resp = self.new_resp.clone();
        self.responses
            .results_async(move |bytes: Vec<u8>| {
                let mut response = new_resp();
                let pending = response.unmarshal_msg(&bytes).map(|_| next(response));
                async move { pending?.await }
            })
            .await
    }
}
