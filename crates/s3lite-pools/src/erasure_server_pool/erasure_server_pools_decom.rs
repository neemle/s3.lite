use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;

impl ErasureServerPools {
pub(super) async fn decom_tiered_object_locked(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        let ObjectRef { bucket, object } = object;
        if options.data_movement {
            self.check_data_movement_copies(ctx, bucket, object, options.clone()).await?;
        }
        let index = self.get_pool_idx_no_lock(ctx, bucket, object, file_info.size).await?;

        if options.data_movement && index == options.src_pool_idx {
            return Err(DataMovementOverwriteErr {
                bucket: bucket.to_string(),
                object: object.to_string(),
                version_id: options.version_id.clone(),
                err: Some(anyhow::Error::new(RebalanceError::SrcDstPoolSame).into()),
            }.into());
        }

        self.server_pools[index as usize].decom_tiered_object(ObjectRef::new(bucket, object), file_info, options.clone()).await
    }
}
