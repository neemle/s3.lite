use crate::*;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use crate::global_heal::bucket_rules::BucketRules;

#[cfg(test)]
#[path = "lifecycle_scheduler_tests.rs"]
mod tests;

// Schedules the lifecycle action that is due for a version healing found.
#[derive(Clone)]
pub struct LifecycleScheduler {
    pub(super) deps: Arc<ObjectLayerDeps>,
    pub(super) ctx: Ctx,
    pub(super) rules: Arc<BucketRules>,
    pub(super) object_layer: Arc<dyn ObjectLayer>,
}

impl LifecycleScheduler {
// Only schedules the action: the version is healed in any case, also one that is expired here.
    pub(super) async fn schedule(&self, bucket: &str, object: &str, file_info: &FileInfo) {
        let Some(lifecycle) = &self.rules.lifecycle else { return };
        let versioned = self.rules.versioning.as_ref().is_some_and(|versioning| versioning.versioned(object));
        let object_info = file_info.to_object_info(&HostDecrypter(self.deps.app.host_ports()), bucket, object, versioned);

        let event = eval_action_from_lifecycle(&self.ctx, (**lifecycle).clone(), self.rules.retention.clone(), self.rules.replication.as_deref(), object_info.clone()).await;
        if event.action.delete_restored() { // if restored copy has expired,delete it synchronously
            apply_expiry_on_transitioned_object(self.deps.app, &self.ctx, self.object_layer.clone(), object_info, new_lifecycle_audit_event(LC_EVENT_SRC_HEAL, event)).await;
        } else if event.action.delete() {
            // Enqueue the expiry, but heal the version: the expiry is
            // decided again under the object lock, with the versions in
            // all pools and the protection it reads then, and can be
            // refused. A skipped version would stay without this drive
            // for as long as it is refused. One that is deleted later
            // costs one heal.
            let expiry_state = self.deps.ilm.expiry_state_now();
            if let Some(expiry_state) = expiry_state {
                expiry_state.enqueue_by_days(object_info, event, LC_EVENT_SRC_HEAL);
            }
        }
    }
}
