use crate::ilm_ports::IlmSlots;
use crate::cmd::{
    ExpiryOp, ExpiryOpMsg, ExpiryState, ExpiryTask, FreeVersionTask,
    ILM_FREE_VERSION_DELETE, Jentry, TierOwnershipError, TierRemoteTuple,
    apply_expiry_on_non_transitioned_objects, apply_expiry_on_transitioned_object,
    audit_log_lifecycle, bug_log_if, delete_object_versions, transition_log_if,
};
use std::sync::Arc;
use anyhow::{Error, anyhow};
use std::collections::HashMap;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use s3lite_types::cmd::{is_err_object_not_found, is_err_version_not_found};
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;
use crate::lowered::cmd_bucket_lifecycle_impl_expiry_state::noncurrent_versions_task::NoncurrentVersionsTask;

impl ExpiryState {
pub fn get_worker_ch(&self, hash: u64) -> Option<mpsc::Sender<ExpiryOpMsg>> {
        let workers = self.workers.read().clone().filter(|workers| !workers.is_empty())?;
        Some(workers[(hash % (workers.len() as u64)) as usize].clone())
    }

pub fn resize_workers(self: &Arc<Self>, worker_count: i32) {
        let worker_count = if worker_count == 0 { 100 } else { worker_count };

        // Lock to avoid multiple resizes to happen at the same time.
        let _guard = self.mu.write();
        // Copy to new array.
        let mut workers: Vec<mpsc::Sender<ExpiryOpMsg>> = self.workers.read().as_deref().cloned().unwrap_or_default();

        if worker_count < 1 || worker_count as usize == workers.len() {
            return;
        }

        while workers.len() < worker_count as usize {
            workers.push(self.spawn_worker());
        }

        while workers.len() > worker_count as usize {
            let worker = workers.pop().unwrap();
            let _ = worker.try_send(None); // worker <- expiryOp(nil)
            self.stats.workers.fetch_add(-1, Ordering::SeqCst);
        }
        // Atomically replace workers.
        *self.workers.write() = Some(Arc::new(workers));
    }

// Starts a worker and returns the sender of its queue.
    pub(crate) fn spawn_worker(self: &Arc<Self>) -> mpsc::Sender<ExpiryOpMsg> {
        let (sender, receiver) = mpsc::channel::<ExpiryOpMsg>(10000);
        let (state, receiver) = (self.clone(), Arc::new(tokio::sync::Mutex::new(receiver)));
        spawn_supervised("ILM expiry worker", self.ctx.to_token(), move || state.clone().worker(receiver.clone()));
        self.stats.workers.fetch_add(1, Ordering::SeqCst);
        sender
    }

// Worker handles 4 types of expiration tasks.
    // 1. Expiry of objects, includes regular and transitioned objects
    // 2. Expiry of noncurrent versions due to NewerNoncurrentVersions
    // 3. Expiry of free-versions, for remote objects of transitioned object which have been expired since.
    // 4. Expiry of remote objects corresponding to objects in a
    // non-versioned/version suspended buckets
    pub(crate) async fn worker(self: Arc<Self>, input: Arc<tokio::sync::Mutex<mpsc::Receiver<ExpiryOpMsg>>>) {
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                message = async { input.lock().await.recv().await } => {
                    // A closed queue, or ResizeWorkers signaling worker to quit
                    let Some(Some(operation)) = message else { return };
                    self.run_operation(operation.as_ref()).await;
                }
            }
        }
    }

pub(crate) async fn run_operation(&self, operation: &dyn ExpiryOp) {
        let operation_any = operation.as_any();
        if let Some(task) = operation_any.downcast_ref::<ExpiryTask>() {
            self.expire_object(task).await;
        } else if let Some(task) = operation_any.downcast_ref::<NoncurrentVersionsTask>() {
            delete_object_versions(self.app, &*self.obj_api, &task.bucket, task.versions.clone(), &task.events).await;
        } else if let Some(entry) = operation_any.downcast_ref::<Jentry>() {
            self.delete_tier_object(entry).await;
        } else if let Some(task) = operation_any.downcast_ref::<FreeVersionTask>() {
            self.delete_free_version(task).await;
        } else {
            bug_log_if(&self.ctx, anyhow!("Invalid work type - {operation:?}"), &[]);
        }
    }

pub(crate) async fn expire_object(&self, task: &ExpiryTask) {
        let audit_event = new_lifecycle_audit_event(task.src, task.event.clone());
        if task.obj_info.transitioned_object.status.is_empty() {
            apply_expiry_on_non_transitioned_objects(self.app, &self.ctx, self.obj_api.clone(), task.obj_info.clone(), audit_event).await;
        } else {
            apply_expiry_on_transitioned_object(self.app, &self.ctx, self.obj_api.clone(), task.obj_info.clone(), audit_event).await;
        }
    }

// Deletes the remote object of a tier journal entry.
    pub(crate) async fn delete_tier_object(&self, entry: &Jentry) {
        let Some(pools) = self.app.infra.pools.clone() else {
            transition_log_if(&self.ctx, Err::<(), Error>(anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable)), &[]);
            return;
        };
        let remote = TierRemoteTuple {
            tier: entry.tier_name.clone(),
            object: entry.remote_object.clone(),
            version_id: entry.remote_version_id.clone(),
        };
        transition_log_if(&self.ctx, pools.delete_tier_tuple(&self.ctx, &entry.bucket, &entry.object, remote).await, &[]);
    }

// Deletes the remote object of an expired free version.
    pub(crate) async fn delete_free_version(&self, task: &FreeVersionTask) {
        let object = &task.object_info;
        let trace = self.app.ilm.lifecycle_sys().trace(object.clone());
        if !object.transitioned_object.free_version {
            // nothing to be done
            return;
        }
        let Some(pools) = self.app.infra.pools.clone() else {
            let unavailable = || anyhow::Error::new(TierOwnershipError::TierOwnershipUnavailable);
            transition_log_if(&self.ctx, Err::<(), Error>(unavailable()), &[]);
            trace(ILM_FREE_VERSION_DELETE, None, Some(&unavailable()));
            return;
        };

        // Check ownership, remove the remote object, and remove only the
        // matching free record while the object lock is held.
        let remote = TierRemoteTuple {
            tier: object.transitioned_object.tier.clone(),
            object: object.transitioned_object.name.clone(),
            version_id: object.transitioned_object.version_id.clone(),
        };
        match pools.delete_tier_tuple(&self.ctx, &object.bucket, &object.name, remote).await {
            Ok(_) => audit_log_lifecycle(self.app.host_ports(), &self.ctx, object.clone(), (ILM_FREE_VERSION_DELETE, HashMap::new()), Arc::from(trace)),
            // An object that is gone already needs no deletion.
            Err(error) if is_err_version_not_found(&error) || is_err_object_not_found(&error) => {}
            Err(error) => {
                transition_log_if(&self.ctx, &error, &[]);
                trace(ILM_FREE_VERSION_DELETE, None, Some(&error));
            }
        }
    }
}
