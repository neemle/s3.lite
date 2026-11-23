use crate::*;
use crate::checked_expiry_refused;
use crate::internal::bucket::{lifecycle, replication};
use crate::internal::bucket::object::lock;

// The lifecycle, retention and replication rules of the bucket an expiry is checked against.
pub(super) struct ExpiryRules {
    pub(super) lifecycle: lifecycle::Lifecycle,
    pub(super) retention: lock::Retention,
    pub(super) replication: Option<replication::Config>,
}

impl ExpiryRules {
pub(super) async fn evaluate(&self, object_info: &ObjectInfo) -> lifecycle::Event {
        eval_action_from_lifecycle(&GLOBAL_CONTEXT, self.lifecycle.clone(), self.retention.clone(), self.replication.as_ref(), object_info.clone()).await
    }

pub(super) async fn restored_copy_expires(&self, object_info: &ObjectInfo) -> bool {
        restored_copy_expires(&GLOBAL_CONTEXT, &self.lifecycle, self.retention.clone(), self.replication.as_ref(), object_info).await
    }

pub(super) fn checked_expiry_refused(&self, object_info: &ObjectInfo, options: &ObjectOptions) -> bool {
        checked_expiry_refused(&self.lifecycle, &self.retention, &self.replication, object_info, &options.expiration.approved_protection)
    }
}
