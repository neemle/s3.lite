//! Items lowered out of `cmd/bucket_lifecycle_incomplete` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::AuditLogOptions;
use anyhow::Error;
use std::collections::HashMap;
use s3lite_service_core::cmd::ILM_EXPIRY;
use s3lite_service_core::cmd::ILM_INCOMPLETE_CHANGED;
use s3lite_service_core::cmd::ILM_INCOMPLETE_LOCKED;
use s3lite_service_core::cmd::ILM_INCOMPLETE_NOT_APPLICABLE;
use s3lite_service_core::cmd::ILM_INCOMPLETE_TIER_UNSUPPORTED;
use s3lite_types::reloc::ilm::LcEventSrc;
use s3lite_types::cmd::ObjectInfo;
use anyhow::anyhow;
use s3lite_service_core::cmd::audit_log_internal;
use s3lite_service_core::cmd::ilm_expiry_not_done;
use s3lite_service_core::cmd::ilm_log_once_if;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::event;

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
        audit_log_internal(&self.app.rt, self.ctx, AuditLogOptions {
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
