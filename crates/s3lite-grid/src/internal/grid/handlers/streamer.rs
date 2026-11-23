use s3lite_ctx::Ctx;
use crate::internal::grid::msg::HandlerID;
use crate::prelude::Result;
use crate::internal::grid::stream::Stream;

// Streamer creates a stream.
#[async_trait::async_trait]
pub trait Streamer: Send + Sync {
    async fn new_stream(&self, ctx: Ctx, handler_id: HandlerID, payload: &[u8]) -> Result<Stream>;
}
