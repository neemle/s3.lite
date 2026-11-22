//! Items lowered out of `cmd/data_scanner/part_06_impl_dynamic_sleeper` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use s3lite_service_core::cmd::AuditLogOptions;
use anyhow::Error;
use std::collections::HashMap;
use s3lite_service_core::cmd::ILM_EXPIRY;
use s3lite_types::cmd::ObjectInfo;
use s3lite_service_core::cmd::audit_log_internal;
use s3lite_ctx::Ctx;

// ILMFreeVersionDelete - audit trail for ILM free-version delete
pub const ILM_FREE_VERSION_DELETE: &str = "ilm:free-version-delete";

// ILMTransition - audit trail for ILM transitioning.
pub const ILM_TRANSITION: &str = " ilm:transition";

pub fn audit_log_lifecycle(runtime: &RuntimeState, ctx: &Ctx, oi: ObjectInfo, (event, tags): (&str, HashMap<String, String>), trace_fn: Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync>) {
    let mut api_name = String::new();
    match event {
        ILM_EXPIRY => {
            api_name = "ILMExpiry".to_string();
        }
        ILM_FREE_VERSION_DELETE => {
            api_name = "ILMFreeVersionDelete".to_string();
        }
        ILM_TRANSITION => {
            api_name = "ILMTransition".to_string();
        }
        _ => {}
    }
    audit_log_internal(
        runtime,
        &ctx.clone(),
        AuditLogOptions {
            event: event.to_string(),
            api_name: api_name,
            bucket: oi.bucket.clone(),
            object: oi.name.clone(),
            version_id: oi.version_id,
            tags: tags.clone(),
            ..Default::default()
        },
    );
    trace_fn(event, Some(tags), None);
}
