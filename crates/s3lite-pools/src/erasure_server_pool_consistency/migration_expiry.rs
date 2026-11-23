use crate::prelude::*;
use crate::*;
use crate::internal::bucket::object::lock as objectlock;
use s3lite_ctx::Ctx;
use crate::internal::bucket::{lifecycle, replication};
use crate::erasure_server_pool_consistency::migration_expired_version::MigrationExpiredVersion;

// MigrationExpiry applies the ILM deletions of the versions that a data movement skipped, one version after the other.
pub(super) struct MigrationExpiry<'a> {
    pub(super) pools: &'a ErasureServerPools,
    pub(super) ctx: &'a Ctx,
    pub(super) object: ObjectRef<'a>,
    pub(super) encoded_object: String,
    pub(super) source: usize,
    pub(super) event_source: LcEventSrc,
    pub(super) lifecycle_config: Arc<lifecycle::Lifecycle>,
    pub(super) retention: objectlock::Retention,
    pub(super) replication_config: Option<replication::Config>,
}

impl MigrationExpiry<'_> {
pub(super) async fn apply_all(&self, expired: &[MigrationExpiredVersion]) -> Result<()> {
        let mut seen_delete_all = false;
        for pending in expired {
            if pending.event.action.delete_all() && std::mem::replace(&mut seen_delete_all, true) {
                continue;
            }
            self.apply(pending).await?;
        }
        Ok(())
    }

pub(super) async fn apply(&self, pending: &MigrationExpiredVersion) -> Result<()> {
        let version_id = migration_version_key(&pending.version.version_id);
        let Some(copies) = self.pools.copies_of_version(self.ctx, ObjectRef::new(self.object.bucket, &self.encoded_object), &version_id).await? else {
            return Ok(());
        };
        let current = self.current_copy(&copies);
        let current_event = eval_action_from_lifecycle(self.ctx, (*self.lifecycle_config).clone(), self.retention.clone(), self.replication_config.as_ref(), current.clone()).await;
        if current_event.action != pending.event.action {
            return Err(Error::new(PreConditionFailed {}));
        }
        if self.expire(current, pending).await {
            return Ok(());
        }
        // A concurrent expiry may have removed the addressed version after
        // the first lookup. Anything still present means the logical delete
        // was not committed and migration must stop before purging its source.
        match self.pools.copies_of_version(self.ctx, ObjectRef::new(self.object.bucket, &self.encoded_object), &version_id).await? {
            Some(_) => Err(Error::new(PreConditionFailed {})),
            None => Ok(()),
        }
    }

fn current_copy(&self, copies: &[PoolObjInfo]) -> ObjectInfo {
        let copy = copies.iter().find(|copy| copy.index == self.source).unwrap_or(&copies[0]);
        let mut current = copy.obj_info.clone();
        current.bucket = self.object.bucket.to_string();
        current.name = self.object.object.to_string();
        current
    }

pub(super) async fn expire(&self, current: ObjectInfo, pending: &MigrationExpiredVersion) -> bool {
        let audit_event = new_lifecycle_audit_event(self.event_source, pending.event.clone());
        if !current.transitioned_object.status.is_empty() && !pending.event.action.delete_all() {
            apply_expiry_on_transitioned_object(self.pools.deps.app, self.ctx, self.pools.arc(), current, audit_event).await
        } else {
            apply_expiry_on_non_transitioned_objects(self.pools.deps.app, self.ctx, self.pools.arc(), current, audit_event).await
        }
    }
}
