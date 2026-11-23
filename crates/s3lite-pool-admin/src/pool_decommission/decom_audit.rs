use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::pool_decommission::decom_step::DecomStep;
use crate::pool_decommission::movement_audit::MovementAudit;

pub(super) fn decom_trace(runtime: HostPorts<'_>, step: DecomStep<'_>) -> admin_types::TraceInfo {
    admin_types::TraceInfo {
        trace_type: admin_types::TRACE_DECOMMISSION,
        time: step.start_time,
        node_name: runtime.node.local_node_name(),
        func_name: format!("decommission.{} (pool-id={})", step.metric.string(), step.pool_idx),
        duration: step.duration,
        path: step.path.to_string(),
        error: step.err.map(ToString::to_string).unwrap_or_default(),
        bytes: step.size,
        ..Default::default()
    }
}

// Reports a call of a data movement, decommission or rebalance, to the audit log.
pub fn audit_log_movement(runtime: HostPorts<'_>, ctx: &Ctx, event: &str, audit: MovementAudit<'_>, err: Option<&Error>) {
    audit_log_internal(runtime, ctx, AuditLogOptions {
        event: event.to_string(),
        api_name: audit.api_name.to_string(),
        bucket: audit.bucket.to_string(),
        object: audit.object.to_string(),
        version_id: audit.version_id.to_string(),
        error: err.map(ToString::to_string).unwrap_or_default(),
        ..Default::default()
    });
}

pub async fn audit_log_decom(runtime: HostPorts<'_>, ctx: &Ctx, audit: MovementAudit<'_>, err: Option<&Error>) {
    audit_log_movement(runtime, ctx, "decommission", audit, err);
}
