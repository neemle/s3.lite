use s3lite_ctx::Ctx;
use std::sync::Arc;
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use crate::internal::grid::handlers::RemoteErr;

// StreamHandlerFn must process a request with its initial payload and answer on 'out'.
// The handler should never close out.
// Buffers sent on out can not be referenced once sent.
// Streams only carry data from the server to the caller: no node sends input messages on a stream.
pub type StreamHandlerFn = Arc<dyn Fn(Ctx, Vec<u8>, mpsc::Sender<Vec<u8>>) -> BoxFuture<'static, Option<RemoteErr>> + Send + Sync>;
