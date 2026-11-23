use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::pool_decommission::decom_audit::audit_log_decom;
use crate::pool_decommission::movement_audit::MovementAudit;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolDecommission1 {
    fn decommission_is_running(&self) -> bool;
    async fn decommission_object(&self, ctx: &Ctx, index: usize, bucket: &str, reader: &mut GetObjectReader) -> Result<()>;
}

impl ErasureServerPoolsPoolDecommission1 for ErasureServerPools {
    fn decommission_is_running(&self) -> bool {
        // z.poolMetaMutex.RLock() -- poolMeta is guarded by its own lock here
        let metadata = self.pool_meta.read();
        metadata.pools.iter().any(|pool| pool.decommission.as_ref().is_some_and(|decommission| !decommission.complete && !decommission.failed && !decommission.canceled))
    }

    async fn decommission_object(&self, ctx: &Ctx, index: usize, bucket: &str, reader: &mut GetObjectReader) -> Result<()> {
        let object_info = reader.obj_info.clone();
        let copy = ObjectCopy { pools: self, ctx, bucket, source_pool: index, object_info: &object_info, label: "decommissionObject", part_checksums: true };
        let error = copy.run(reader).await;

        // defer func() { gr.Close(); auditLogDecom(...) }()
        let _ = reader.close(); // Go ignores the returned error
        let audit = MovementAudit { api_name: "DecomCopyData", bucket: &object_info.bucket, object: &object_info.name, version_id: &object_info.version_id };
        audit_log_decom(self.deps.host, ctx, audit, error.as_ref().err()).await;
        error
    }
}
