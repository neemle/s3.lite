use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::removed_records::{removals_are_real, removed_path};
use std::collections::HashSet;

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
        // On a volume shared with the original server the removals kept beside the records are listed with them, each
        // under the name of its record.
        let removed = removed_path(&self.path_prefix).filter(|_| removals_are_real(self.obj_api.sys_dirs()));
        let shared = removed.is_some();
        let mut listed = HashSet::new();
        for prefix in std::iter::once(self.path_prefix.clone()).chain(removed) {
            if !self.walk_prefix(&prefix, shared.then_some(&mut listed)).await {
                return;
            }
        }
    }

    // Sends the names below `prefix` (but those in `listed`, when there is such a set); false when the walk failed to start
    // or the context was canceled.
    async fn walk_prefix(&self, prefix_path: &str, mut listed: Option<&mut HashSet<String>>) -> bool {
        // Allocate new results channel to receive ObjectInfo.
        let (obj_info_sender, mut obj_info_receiver) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);

        let prefix = BucketPrefix::new(self.obj_api.sys_dirs().meta(), prefix_path);
        if let Err(error) = self.obj_api.walk(&self.ctx, prefix, obj_info_sender, WalkOptions::default()).await {
            self.send(ItemOrErr { err: Some(error), item: String::new() }).await;
            return false;
        }

        while let Some(object) = obj_info_receiver.recv().await {
            if let Some(error) = object.err
                && !self.send(ItemOrErr { err: Some(error), item: String::new() }).await {
                    return false;
                }
            let item = object.item.name.strip_prefix(prefix_path).unwrap_or(&object.item.name).to_string();
            let item = item.strip_suffix(SLASH_SEPARATOR).unwrap_or(&item).to_string();
            if listed.as_mut().is_some_and(|listed| !listed.insert(item.clone())) {
                continue;
            }
            if !self.send(ItemOrErr { item, err: None }).await {
                return false;
            }
        }
        true
    }
}
