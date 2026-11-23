use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::restore_stage::restore_stage::RestoreStage;
use crate::restore_stage::stage_plan::StagePlan;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsRestoreStage1 {
    // stageRestore downloads the tier copy of the version opts address and
    // erasure-codes it, part by part, into the tmp volume of the drives of this
    // set, as heal writes the parts it rebuilds. It holds no object lock. A drive
    // that fails to write any part, or that misses a part afterwards, for
    // example because its tmp volume was moved away when its server restarted,
    // takes no further part and no part in the commit.
    async fn stage_restore(&self, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> Result<RestoreStage>;
}

impl ErasureObjectsRestoreStage1 for ErasureObjects {
    // stageRestore downloads the tier copy of the version opts address and
    // erasure-codes it, part by part, into the tmp volume of the drives of this
    // set, as heal writes the parts it rebuilds. It holds no object lock. A drive
    // that fails to write any part, or that misses a part afterwards, for
    // example because its tmp volume was moved away when its server restarted,
    // takes no further part and no part in the commit.
    async fn stage_restore(&self, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> Result<RestoreStage> {
        let version = VersionRef { bucket, object, version_id: &options.version_id };
        let mut plan = StagePlan::prepare(self, ctx, bucket, object, options).await.map_err(|error| version.object_err(error))?;
        match plan.stage(options).await {
            Ok(()) => Ok(plan.state),
            Err(error) => {
                self.delete_all(self.sys().tmp(), &plan.state.tmp_id).await;
                Err(error)
            }
        }
    }
}
