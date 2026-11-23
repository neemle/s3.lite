use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool::walk_cancel::WalkCancel;

// WalkResults sends the results of a walk to its caller.
pub(super) struct WalkResults {
    pub(super) results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
    pub(super) parent_ctx: Ctx,
    pub(super) cancel: Arc<WalkCancel>,
}

impl WalkResults {
// sendErr: select on results<- or parentCtx.Done()
    pub(super) async fn send_err(&self, err: Error) {
        tokio::select! {
            _ = self.results.send(ItemOrErr::<ObjectInfo> { item: ObjectInfo::default(), err: Some(err) }) => {}
            _ = self.parent_ctx.cancelled() => {}
        }
    }

// Returns false when the walk was cancelled.
    pub(super) async fn send(&self, object_info: ObjectInfo) -> bool {
        tokio::select! {
            _ = self.results.send(ItemOrErr::<ObjectInfo> { item: object_info, err: None }) => true,
            _ = self.cancel.ctx.cancelled() => {
                self.send_err(self.cancel.cause()).await;
                false
            }
        }
    }
}
