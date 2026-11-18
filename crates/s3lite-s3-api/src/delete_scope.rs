//! The callbacks the object layer evaluates while it holds the delete lock (the stored version is read there): the
//! replication decision with the tier sweeper state, and the retention / governance-bypass check. They outlive the call of
//! the operation, so they own what they need (`Scope`).
use s3lite_services::cmd::ReqHead;
use crate::ctx::Cx;
use crate::delete::{target, Sweeper};
use crate::delete_multi_run::Sweepers;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::{EvalMetadataFn, EvalRetentionBypassFn, ObjectOptions};
use s3lite_services::cmd::{ AuthCtx,check_replicate_delete, DeleteCheck, DeleteRetentionCheck, AppState, ObjectToDelete};
use s3lite_types::cmd::{is_err_object_not_found, ObjectInfo};
use s3lite_types::reloc::replication::ReplicateDecision;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use std::sync::{Arc, PoisonError};

/// What a callback needs from the request, by value.
#[derive(Clone)]
pub(crate) struct Scope {
    pub state: &'static AppState,
    pub ctx: Ctx,
    pub head: ReqHead,
    pub bucket: String,
    pub key: String,
}

/// What the object layer read of the stored version: its info and the error of the read.
type Read = (ObjectInfo, Option<anyhow::Error>);
/// What an evaluation answers: the info to go on with, the replication decision and an error that stops the delete.
type Evaluated = (ObjectInfo, ReplicateDecision, Option<anyhow::Error>);

/// What the retention callback decides on.
#[derive(Clone)]
struct Guard {
    /// The version the request addresses (empty for the latest one).
    version: String,
    /// The unaddressed delete of a locked bucket without versioning must read the stored version.
    unaddressed: bool,
    versioned: bool,
    marker: bool,
}

impl Guard {
    /// Whether the stored version has to be checked for protection.
    fn applies(&self, read_failed: bool) -> bool {
        !self.version.is_empty() || self.unaddressed || (!self.versioned && !self.marker && !read_failed)
    }
}

impl Scope {
    pub(crate) fn new(context: &Cx, bucket: &str, key: &str) -> Scope {
        Scope { state: context.state, ctx: context.ctx.clone(), head: (*context.head).clone(), bucket: bucket.to_string(), key: key.to_string() }
    }

    /// The replication decision of the delete and the transition state of the stored version for the sweeper.
    pub(crate) fn metadata_fn(&self, options: &ObjectOptions, replica: bool, sweeper: Sweeper) -> EvalMetadataFn {
        let (scope, options) = (self.clone(), options.clone());
        Arc::new(move |oi: ObjectInfo, gerr: Option<anyhow::Error>| {
            let (scope, options, sweeper) = (scope.clone(), options.clone(), sweeper.clone());
            Box::pin(async move { scope.evaluate(&options, replica, &sweeper, (oi, gerr)).await })
        })
    }

    async fn evaluate(&self, options: &ObjectOptions, replica: bool, sweeper: &Sweeper, stored: Read) -> Evaluated {
        let (object_info, gerr) = stored;
        if replica {
            return (object_info, ReplicateDecision::default(), None); // no need to check replication on the receiver
        }
        let dsc = self.decide(options, &object_info, gerr.as_ref()).await;
        if gerr.is_none() {
            // Mutations of objects on versioning suspended buckets affect their null version.
            sweeper.lock().unwrap_or_else(PoisonError::into_inner).set_transition_state(object_info.transitioned_object.clone());
        }
        (object_info, dsc, None)
    }

    pub(crate) async fn decide(&self, options: &ObjectOptions, oi: &ObjectInfo, gerr: Option<&anyhow::Error>) -> ReplicateDecision {
        let dobj = target(&self.key, &options.version_id);
        self.decide_for(&dobj, options, (oi, gerr)).await
    }

    /// The replication decision for the delete of `dobj`, given what the object layer read of the stored version.
    pub(crate) async fn decide_for(&self, dobj: &ObjectToDelete, options: &ObjectOptions, stored: (&ObjectInfo, Option<&anyhow::Error>)) -> ReplicateDecision {
        let (oi, gerr) = stored;
        check_replicate_delete(self.state, &self.ctx, &DeleteCheck { bucket: &self.bucket, request: dobj, version: oi, options, lookup_error: gerr }).await
    }

    /// DeleteObjects: the retention check of one object, refused as it is (a missing object is no exception here).
    pub(crate) fn bypass_fn(&self, object: &ObjectToDelete) -> EvalRetentionBypassFn {
        let (scope, mut object) = (self.clone(), object.clone());
        if object.version_id.is_empty() {
            object.version_id = NULL_VERSION_ID.to_string();
        }
        Arc::new(move |oi: ObjectInfo, gerr: Option<anyhow::Error>| {
            let (scope, object) = (scope.clone(), object.clone());
            Box::pin(async move { scope.retention_check(&AuthCtx::of(scope.state), &object).enforce_bypass(&oi, gerr).await })
        })
    }

    /// DeleteObjects: the transition state of the stored version for the sweeper of the entry and, with replication rules,
    /// the decision made under the lock for the object (with the replication fields it carries).
    pub(crate) fn batch_metadata_fn(&self, object: &ObjectToDelete, options: &ObjectOptions, slot: (bool, Sweepers, usize)) -> EvalMetadataFn {
        let (scope, object, options) = (self.clone(), object.clone(), options.clone());
        Arc::new(move |oi: ObjectInfo, gerr: Option<anyhow::Error>| {
            let (scope, object, options, slot) = (scope.clone(), object.clone(), options.clone(), slot.clone());
            Box::pin(async move { scope.evaluate_entry(&object, &options, slot, (oi, gerr)).await })
        })
    }

    async fn evaluate_entry(&self, object: &ObjectToDelete, options: &ObjectOptions, slot: (bool, Sweepers, usize), stored: Read) -> Evaluated {
        let (object_info, gerr) = stored;
        let (replicate, sweepers, index) = slot;
        if gerr.is_none() {
            let mut all = sweepers.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(sweeper) = all[index].as_mut() {
                sweeper.set_transition_state(object_info.transitioned_object.clone());
            }
        }
        if !replicate {
            return (object_info, ReplicateDecision::default(), None);
        }
        let dsc = self.decide_for(object, options, (&object_info, gerr.as_ref())).await;
        (object_info, dsc, None)
    }

    /// Arms the retention check of the delete. An unaddressed delete of a locked bucket that does not version must not
    /// replace a locked version (`RefuseLockedOverwrite`).
    pub(crate) fn guard_retention(&self, options: &mut ObjectOptions, version: &str, locked: bool) {
        let unaddressed = version.is_empty() && !options.versioned && !options.delete_marker && locked;
        if unaddressed {
            options.refuse_locked_overwrite = true;
        }
        let guard = Guard { version: version.to_string(), unaddressed, versioned: options.versioned, marker: options.delete_marker };
        options.set_eval_retention_bypass_fn(self.retention_fn(guard));
    }

    fn retention_fn(&self, guard: Guard) -> EvalRetentionBypassFn {
        let scope = self.clone();
        Arc::new(move |goi: ObjectInfo, gerr: Option<anyhow::Error>| {
            let (scope, guard) = (scope.clone(), guard.clone());
            Box::pin(async move { scope.check_retention(&guard, goi, gerr).await })
        })
    }

    fn retention_check<'a>(&'a self, auth: &'a AuthCtx<'a>, object: &'a ObjectToDelete) -> DeleteRetentionCheck<'a> {
        DeleteRetentionCheck { auth, ctx: &self.ctx, request_head: &self.head, bucket: &self.bucket, object }
    }

    async fn check_retention(&self, guard: &Guard, goi: ObjectInfo, gerr: Option<anyhow::Error>) -> anyhow::Result<()> {
        if !guard.applies(gerr.is_some()) {
            return Ok(());
        }
        let version = if guard.version.is_empty() { NULL_VERSION_ID } else { guard.version.as_str() };
        let dobj = target(&self.key, version);
        match self.retention_check(&AuthCtx::of(self.state), &dobj).enforce_bypass(&goi, gerr).await {
            Err(err) if !is_err_object_not_found(&err) => Err(err),
            _ => Ok(()),
        }
    }
}
