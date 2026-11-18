//! PORT OF go-src/internal/logger/audit.go (150 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use crate::admin_types::logger::audit;
use crate::internal::logger::message::audit as internalAudit;

/// A request and its response as the audit entry reads them (what Go's `AuditLog` took as `w` and `r`).
pub struct AuditCall<'a> {
    /// `r.Host`.
    pub host: &'a str,
    /// `r.URL.Path`.
    pub path: &'a str,
    /// `r.URL.RawQuery`.
    pub raw_query: &'a str,
    /// The client address (`handlers.GetSourceIP(r)`).
    pub remote_host: &'a str,
    /// `r.ContentLength`.
    pub content_length: i64,
    pub request_headers: &'a http::HeaderMap,
    pub response_headers: &'a http::HeaderMap,
}

// SetAuditEntry sets Audit info in the context.
pub fn set_audit_entry(ctx: &Ctx, audit: Arc<audit::Entry>) -> Ctx {
    ctx.with_value(audit)
}

// GetAuditEntry returns Audit entry if set.
pub fn get_audit_entry(ctx: &Ctx) -> Option<Arc<audit::Entry>> {
    if let Some(entry) = ctx.value::<Arc<audit::Entry>>() {
        return Some(entry);
    }
    let entry = audit::Entry {
        version: internalAudit::VERSION.to_string(),
        deployment_id: deployment_id(),
        time: Timestamp::now(),
        ..Default::default()
    };
    Some(Arc::new(entry))
}

// AuditLogWith - logs audit logs to all audit targets. `call` is the request with its response; without it the entry of
// the context is sent. `response` carries the response statistics (the status, sizes and timings of the reply).
pub fn audit_log_with(
    ctx: &Ctx,
    call: Option<&AuditCall<'_>>,
    claims: (HashMap<String, serde_json::Value>, &[&str]),
    response: Option<ResponseInfo>,
) {
    let audit_tgts = audit_targets();
    if audit_tgts.is_empty() {
        return;
    }

    let entry = match call {
        Some(call) => {
            let Some(entry) = incoming_entry(ctx, call, claims, response) else { return };
            entry
        }
        None => get_audit_entry(ctx).map(|audit_entry| (*audit_entry).clone()).unwrap_or_default(),
    };

    // Send audit logs only to http targets.
    for target in audit_tgts.iter() {
        if let Err(error) = target.deliver_entry(ctx, &entry) {
            log_once_if(
                ctx,
                "logging",
                Some(&anyhow!("Unable to send audit event(s) to the target `{}`: {}", target.string(), error)),
                "send-audit-event-failure",
                &[],
            );
        }
    }
}

// The entry of a request that is inbound for this API call; None while the context carries no request info.
fn incoming_entry(
    ctx: &Ctx,
    call: &AuditCall<'_>,
    (req_claims, filter_keys): (HashMap<String, serde_json::Value>, &[&str]),
    response: Option<ResponseInfo>,
) -> Option<audit::Entry> {
    let req_info = get_req_info(ctx)?;
    let mut entry = internalAudit::to_entry(call, req_claims, &deployment_id());
    // indicates all requests for this API call are inbound
    entry.trigger = "incoming".to_string();
    for filter_key in filter_keys.iter() {
        entry.req_claims.remove(*filter_key);
        entry.req_query.remove(*filter_key);
        entry.req_header.remove(*filter_key);
        entry.resp_header.remove(*filter_key);
    }
    entry.access_key = req_info.cred.read().access_key.clone();
    entry.parent_user = req_info.cred.read().parent_user.clone();
    fill_api(&mut entry, &req_info, call.content_length, response);
    entry.tags = tags_of(&req_info);
    Some(entry)
}

// The `API` block of the entry: what was called and how the reply went.
fn fill_api(entry: &mut audit::Entry, req_info: &ReqInfo, input_bytes: i64, response: Option<ResponseInfo>) {
    entry.api.name = req_info.api.clone();
    entry.api.bucket = req_info.bucket_name.get();
    entry.api.object = req_info.object_name.get();
    entry.api.objects = req_info
        .objects
        .iter()
        .map(|ov| audit::ObjectVersion { object_name: ov.object_name.clone(), version_id: ov.version_id.clone() })
        .collect();
    entry.api.input_bytes = input_bytes;
    entry.api.output_bytes = -1; // -1: unknown output bytes
    let Some(rr) = response else { return };
    entry.api.status = status_text(rr.status_code).to_string();
    entry.api.status_code = i32::from(rr.status_code) as _;
    entry.api.output_bytes = rr.output_bytes;
    entry.api.header_bytes = rr.header_bytes;
    let time_to_response = (Timestamp::now() - rr.start_time).num_nanoseconds().unwrap_or(0);
    entry.api.time_to_response = time_to_response.to_string() + "ns";
    entry.api.time_to_response_in_ns = time_to_response.to_string();
    // ignore cases for ttfb when its zero.
    if !rr.ttfb.is_zero() {
        entry.api.time_to_first_byte = rr.ttfb.as_nanos().to_string() + "ns";
        entry.api.time_to_first_byte_in_ns = rr.ttfb.as_nanos().to_string();
    }
}

// The tags of the request as the entry lists them. The read lock is held, so `reqInfo.GetTagsMap()` cannot be used.
fn tags_of(req_info: &ReqInfo) -> HashMap<String, serde_json::Value> {
    let tags_guard = req_info.r_lock(); // reqInfo.RLock(); defer reqInfo.RUnlock()
    tags_guard.iter().map(|tag| (tag.key.clone(), serde_json::Value::String(tag.val.clone()))).collect()
}

// Go's `http.StatusText`: the http crate's reasons, except for the three codes whose reason Go spells differently.
fn status_text(code: u16) -> &'static str {
    match code {
        413 => "Request Entity Too Large",
        414 => "Request URI Too Long",
        416 => "Requested Range Not Satisfiable",
        _ => http::StatusCode::from_u16(code).ok().and_then(|status| status.canonical_reason()).unwrap_or(""),
    }
}
