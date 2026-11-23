use s3lite_ctx::Ctx;
use crate::internal::grid::msg::HandlerID;
use crate::prelude::Result;

// Requester is able to send requests to a remote.
#[async_trait::async_trait]
pub trait Requester: Send + Sync {
    async fn request(&self, ctx: Ctx, handler_id: HandlerID, req: &[u8]) -> Result<Vec<u8>>;
}
