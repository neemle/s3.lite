use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureServerPoolRebalance1 {
    async fn list_objects_to_rebalance(&self, ctx: &Ctx, bucket_name: &str, callback: MetaCacheEntryCallback) -> Result<()>;
}

impl ErasureObjectsErasureServerPoolRebalance1 for ErasureObjects {
    async fn list_objects_to_rebalance(&self, ctx: &Ctx, bucket_name: &str, callback: MetaCacheEntryCallback) -> Result<()> {
        let (disks, _) = self.get_online_disks_with_healing(false).await;
        if disks.is_empty() {
            return Err(anyhow!("no online drives found for set with endpoints {:?}", self.get_endpoints()));
        }

        // However many we ask, versions must exist on ~50%
        let listing_quorum = self.set_drive_count.div_ceil(2) as i32;

        list_path_raw(ctx, data_movement_listing(disks, bucket_name, "", listing_quorum, callback)).await
    }

    // (see above: erasureObjects::listObjectsToRebalance)
}
