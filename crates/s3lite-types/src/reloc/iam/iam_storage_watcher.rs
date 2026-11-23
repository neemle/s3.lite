use s3lite_ctx::Ctx;
use crate::reloc::iam::IamWatchEvent;

// iamStorageWatcher is implemented by `IAMStorageAPI` implementers that
// additionally support watching storage for changes.
pub trait IamStorageWatcher {
    fn watch(&self, ctx: &Ctx, key_path: &str) -> tokio::sync::mpsc::Receiver<IamWatchEvent>;
}
