//! PORT OF go-src/internal/logger/audit.go (150 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
pub fn SetAuditEntry(ctx: &Ctx, audit: Arc<audit::Entry>) -> Ctx {
    ctx.with_value(audit)
}

// GetAuditEntry returns Audit entry if set.
pub fn GetAuditEntry(ctx: &Ctx) -> Option<Arc<audit::Entry>> {
    if let Some(r) = ctx.value::<Arc<audit::Entry>>() {
        return Some(r);
    }
    let r = audit::Entry {
        Version: internalAudit::Version.to_string(),
        DeploymentID: DeploymentID(),
        Time: Timestamp::now(),
        ..Default::default()
    };
    Some(Arc::new(r))
}

// AuditLogWith - logs audit logs to all audit targets. `call` is the request with its response; without it the entry of
// the context is sent. `response` carries the response statistics (the status, sizes and timings of the reply).
pub fn AuditLogWith(
    ctx: &Ctx,
    call: Option<&AuditCall<'_>>,
    claims: (HashMap<String, serde_json::Value>, &[&str]),
    response: Option<ResponseInfo>,
) {
    let auditTgts = AuditTargets();
    if auditTgts.is_empty() {
        return;
    }

    let entry = match call {
        Some(call) => {
            let Some(entry) = incoming_entry(ctx, call, claims, response) else { return };
            entry
        }
        None => GetAuditEntry(ctx).map(|e| (*e).clone()).unwrap_or_default(),
    };

    // Send audit logs only to http targets.
    for t in auditTgts.iter() {
        if let Err(err) = t.Send(ctx, &entry) {
            LogOnceIf(
                ctx,
                "logging",
                Some(&anyhow!("Unable to send audit event(s) to the target `{}`: {}", t.String(), err)),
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
    (reqClaims, filterKeys): (HashMap<String, serde_json::Value>, &[&str]),
    response: Option<ResponseInfo>,
) -> Option<audit::Entry> {
    let reqInfo = GetReqInfo(ctx)?;
    let mut entry = internalAudit::ToEntry(call, reqClaims, &DeploymentID());
    // indicates all requests for this API call are inbound
    entry.Trigger = "incoming".to_string();
    for filterKey in filterKeys.iter() {
        entry.ReqClaims.remove(*filterKey);
        entry.ReqQuery.remove(*filterKey);
        entry.ReqHeader.remove(*filterKey);
        entry.RespHeader.remove(*filterKey);
    }
    entry.AccessKey = reqInfo.Cred.read().AccessKey.clone();
    entry.ParentUser = reqInfo.Cred.read().ParentUser.clone();
    fill_api(&mut entry, &reqInfo, call.content_length, response);
    entry.Tags = tags_of(&reqInfo);
    Some(entry)
}

// The `API` block of the entry: what was called and how the reply went.
fn fill_api(entry: &mut audit::Entry, reqInfo: &ReqInfo, inputBytes: i64, response: Option<ResponseInfo>) {
    entry.API.Name = reqInfo.API.clone();
    entry.API.Bucket = reqInfo.BucketName.get();
    entry.API.Object = reqInfo.ObjectName.get();
    entry.API.Objects = reqInfo
        .Objects
        .iter()
        .map(|ov| audit::ObjectVersion { ObjectName: ov.ObjectName.clone(), VersionID: ov.VersionID.clone() })
        .collect();
    entry.API.InputBytes = inputBytes;
    entry.API.OutputBytes = -1; // -1: unknown output bytes
    let Some(rr) = response else { return };
    entry.API.Status = status_text(rr.StatusCode).to_string();
    entry.API.StatusCode = i32::from(rr.StatusCode) as _;
    entry.API.OutputBytes = rr.OutputBytes;
    entry.API.HeaderBytes = rr.HeaderBytes;
    let timeToResponse = (Timestamp::now() - rr.StartTime).num_nanoseconds().unwrap_or(0);
    entry.API.TimeToResponse = timeToResponse.to_string() + "ns";
    entry.API.TimeToResponseInNS = timeToResponse.to_string();
    // ignore cases for ttfb when its zero.
    if !rr.TTFB.is_zero() {
        entry.API.TimeToFirstByte = rr.TTFB.as_nanos().to_string() + "ns";
        entry.API.TimeToFirstByteInNS = rr.TTFB.as_nanos().to_string();
    }
}

// The tags of the request as the entry lists them. The read lock is held, so `reqInfo.GetTagsMap()` cannot be used.
fn tags_of(reqInfo: &ReqInfo) -> HashMap<String, serde_json::Value> {
    let tagsGuard = reqInfo.RLock(); // reqInfo.RLock(); defer reqInfo.RUnlock()
    tagsGuard.iter().map(|t| (t.Key.clone(), serde_json::Value::String(t.Val.clone()))).collect()
}

// Go's `http.StatusText`: the http crate's reasons, except for the three codes whose reason Go spells differently.
fn status_text(code: u16) -> &'static str {
    match code {
        413 => "Request Entity Too Large",
        414 => "Request URI Too Long",
        416 => "Requested Range Not Satisfiable",
        _ => http::StatusCode::from_u16(code).ok().and_then(|s| s.canonical_reason()).unwrap_or(""),
    }
}
