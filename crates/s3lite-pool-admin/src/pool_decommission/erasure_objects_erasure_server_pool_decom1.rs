use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureServerPoolDecom1 {
    async fn list_objects_to_decommission(&self, ctx: &Ctx, bucket_info: &DecomBucketInfo, callback: MetaCacheEntryCallback) -> Result<()>;
}

impl ErasureObjectsErasureServerPoolDecom1 for ErasureObjects {
    async fn list_objects_to_decommission(&self, ctx: &Ctx, bucket_info: &DecomBucketInfo, callback: MetaCacheEntryCallback) -> Result<()> {
        let (disks, _) = self.get_online_disks_with_healing(false).await;
        if disks.is_empty() {
            return Err(anyhow!("no online drives found for set with endpoints {}", self.get_endpoints().iter().map(s3lite_types::cmd::Endpoint::string).collect::<Vec<_>>().join(",")));
        }

        // However many we ask, versions must exist on ~50%
        let listing_quorum = self.set_drive_count.div_ceil(2) as i32;

        list_path_raw(ctx, data_movement_listing(disks, &bucket_info.name, &bucket_info.prefix, listing_quorum, callback)).await
    }
}
