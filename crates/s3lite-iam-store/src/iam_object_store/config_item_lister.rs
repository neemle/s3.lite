use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

// The task behind `list_iam_config_items`: walks the prefix and sends every object name (or the walk's error) until
// the walk ends or the context is canceled. The channel closes when the task ends.
pub(super) struct ConfigItemLister {
    pub(super) ctx: Ctx,
    pub(super) obj_api: Arc<dyn ObjectLayer>,
    pub(super) path_prefix: String,
    pub(super) sender: tokio::sync::mpsc::Sender<ItemOrErr<String>>,
}

impl ConfigItemLister {
    // Sends one message; false when the context was canceled first.
    async fn send(&self, message: ItemOrErr<String>) -> bool {
        tokio::select! {
            _ = self.sender.send(message) => true,
            _ = self.ctx.cancelled() => false,
        }
    }

    pub(super) async fn run(self) {
        // Allocate new results channel to receive ObjectInfo.
        let (obj_info_sender, mut obj_info_receiver) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);

        let prefix = BucketPrefix::new(self.obj_api.sys_dirs().meta(), &self.path_prefix);
        if let Err(error) = self.obj_api.walk(&self.ctx, prefix, obj_info_sender, WalkOptions::default()).await {
            self.send(ItemOrErr { err: Some(error), item: String::new() }).await;
            return;
        }

        while let Some(object) = obj_info_receiver.recv().await {
            if let Some(error) = object.err
                && !self.send(ItemOrErr { err: Some(error), item: String::new() }).await {
                    return;
                }
            let item = object.item.name.strip_prefix(self.path_prefix.as_str()).unwrap_or(&object.item.name).to_string();
            let item = item.strip_suffix(SLASH_SEPARATOR).unwrap_or(&item).to_string();
            if !self.send(ItemOrErr { item, err: None }).await {
                return;
            }
        }
    }
}
