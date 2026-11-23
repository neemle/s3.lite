//! Items lowered out of `cmd/bucket_lifecycle_incomplete` so that the crates form a DAG (services split, phase A).

use crate::cmd::{ILM_INCOMPLETE_BUDGET, ILM_INCOMPLETE_CHANGED, ILM_INCOMPLETE_ERROR, ILM_INCOMPLETE_HISTORY_UNAVAILABLE, ILM_INCOMPLETE_LOCKED, ILM_INCOMPLETE_NOT_APPLICABLE, ILM_INCOMPLETE_TIER_UNSUPPORTED};
use s3lite_types::cmd::ObjectLocked;
use crate::cmd::AppState;
use crate::cmd::AuditLogOptions;
use crate::cmd::DeleteAllError;
use anyhow::Error;
use std::collections::HashMap;
use crate::cmd::ILM_EXPIRY;
use s3lite_types::reloc::ilm::LcEventSrc;
use crate::cmd::LifecycleError;
use s3lite_types::cmd::ObjectInfo;
use anyhow::anyhow;
use crate::cmd::audit_log_internal;
use crate::cmd::ilm_log_once_if;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_read_quorum;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_types::cmd::is_err_write_quorum;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::event;

// ilmExpiryNotDone classifies the error of an ILM expiry that did not remove
// what it addressed. A version that is already gone is not counted.
pub fn ilm_expiry_not_done(err: Option<&Error>) -> (String, bool) {
    let Some(err) = err else { return ("".to_string(), false) };
    if is_err_object_not_found(err) || is_err_version_not_found(err) {
        return ("".to_string(), false);
    } else if s3lite_errkit::has(err, &DeleteAllError::DeleteAllTiered) {
        return (ILM_INCOMPLETE_TIER_UNSUPPORTED.to_string(), true);
    } else if s3lite_errkit::has(err, &DeleteAllError::DeleteAllChanged) {
        return (ILM_INCOMPLETE_CHANGED.to_string(), true);
    } else if s3lite_errkit::has(err, &DeleteAllError::DeleteAllBudget) {
        return (ILM_INCOMPLETE_BUDGET.to_string(), true);
    } else if s3lite_errkit::has(err, &LifecycleError::LifecycleNotApplicable) {
        return (ILM_INCOMPLETE_NOT_APPLICABLE.to_string(), true);
    }
    if s3lite_errkit::find::<_, ObjectLocked>(&err).is_some() {
        return (ILM_INCOMPLETE_LOCKED.to_string(), true);
    }
    if is_err_read_quorum(err) || is_err_write_quorum(err) {
        return (ILM_INCOMPLETE_HISTORY_UNAVAILABLE.to_string(), true);
    }
    (ILM_INCOMPLETE_ERROR.to_string(), true)
}

// ilmExpiryRefused reports whether reason is a refusal, which changes
// nothing, rather than a failure.
pub fn ilm_expiry_refused(reason: &str) -> bool {
    matches!(reason, ILM_INCOMPLETE_NOT_APPLICABLE | ILM_INCOMPLETE_LOCKED | ILM_INCOMPLETE_TIER_UNSUPPORTED | ILM_INCOMPLETE_CHANGED)
}

// An ILM expiry of one object version, to be reported when it ended with an error.
pub struct IlmExpiryReport<'a> {
    pub app: &'a AppState,
    pub ctx: &'a Ctx,
    pub object: &'a ObjectInfo,
    pub event: lifecycle::Event,
    pub source: LcEventSrc,
    pub log_id: &'a str,
    pub trace_fn: &'a dyn Fn(&str, HashMap<String, String>, Option<&Error>),
}

impl IlmExpiryReport<'_> {
    // reportILMExpiryNotDone reports an ILM expiry of the object that ended with error. It
    // reports nothing and returns false when error says the version is already
    // gone; the caller reports that as it did before.
    pub fn report_not_done(&self, error: &Error) -> bool {
        let (reason, counted) = ilm_expiry_not_done(Some(error));
        if !counted {
            return false;
        }
        self.app.ilm.ilm_incomplete.add(&reason);
        if ilm_expiry_refused(&reason) {
            self.trace("refused", &reason, error);
            return true;
        }
        self.trace("failed", &reason, error);
        self.audit_and_log(reason, error);
        true
    }

    pub fn trace(&self, result: &str, reason: &str, error: &Error) {
        let details = HashMap::from([
            ("result".to_string(), result.to_string()),
            ("reason".to_string(), reason.to_string()),
            ("version-id".to_string(), self.object.version_id.clone()),
        ]);
        (self.trace_fn)(ILM_EXPIRY, details, Some(error));
    }

    pub fn audit_and_log(&self, reason: String, error: &Error) {
        let object = self.object;
        let mut tags = new_lifecycle_audit_event(self.source, self.event.clone()).tags();
        tags.insert("version-id".to_string(), object.version_id.clone());
        tags.insert("ilm-incomplete-reason".to_string(), reason);
        audit_log_internal(self.app.host_ports(), self.ctx, AuditLogOptions {
            event: ILM_EXPIRY.to_string(),
            api_name: "ILMExpiry".to_string(),
            bucket: object.bucket.clone(),
            object: object.name.clone(),
            version_id: object.version_id.clone(),
            error: error.to_string(),
            tags,
            ..Default::default()
        });
        ilm_log_once_if(self.ctx, anyhow!("ILM expiry of {}/{} ({}) not done: {}", object.bucket, object.name, object.version_id, error), self.log_id, &[]);
    }
}

// ilmExpiryEventName is the notification of an expiry that completed. An
// expiry that addressed no version ID (Expiration of a latest version in a
// versioned or suspended bucket) and whose result is a delete marker created
// that marker, also when the marker takes the null version ID of the version
// it replaces. Any other expiry removed the version it addressed, also when
// that version was itself a delete marker.
pub fn ilm_expiry_event_name(requested_version_id: &str, result: &ObjectInfo) -> event::Name {
    if requested_version_id.is_empty() && result.delete_marker {
        return event::OBJECT_REMOVED_DELETE_MARKER_CREATED;
    }
    event::OBJECT_REMOVED_DELETE
}
