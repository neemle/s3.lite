//! PORT OF go-src/internal/logger/audit.go (150 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use crate::admin_types::logger::audit;
use crate::internal::logger::message::audit as internalAudit;
use crate::vendor::net_http as http;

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

// AuditLog - logs audit logs to all audit targets.
pub fn AuditLog(ctx: &Ctx, w: Option<&dyn http::ResponseWriter>, r: Option<&http::Request>, reqClaims: HashMap<String, serde_json::Value>, filterKeys: &[&str]) {
    // The response statistics come from a hook: nothing asks for them while no audit target is configured.
    if AuditTargets().is_empty() {
        return;
    }
    AuditLogWith(ctx, w, r, (reqClaims, filterKeys), r.and_then(ResponseInfoOf));
}

// AuditLogWith - AuditLog with the response statistics given (a handler that is not run through the response recorder
// knows them from the reply it built).
pub fn AuditLogWith(ctx: &Ctx, w: Option<&dyn http::ResponseWriter>, r: Option<&http::Request>, (reqClaims, filterKeys): (HashMap<String, serde_json::Value>, &[&str]), response: Option<ResponseInfo>) {
    let auditTgts = AuditTargets();
    if auditTgts.is_empty() {
        return;
    }

    let mut entry: audit::Entry = Default::default();
    if let (Some(w), Some(r)) = (w, r) {
        let Some(reqInfo) = GetReqInfo(ctx) else { return };
        let tagsGuard = reqInfo.RLock(); // reqInfo.RLock(); defer reqInfo.RUnlock()

        entry = internalAudit::ToEntry(w, r, reqClaims, &DeploymentID());
        // indicates all requests for this API call are inbound
        entry.Trigger = "incoming".to_string();

        for filterKey in filterKeys.iter() {
            entry.ReqClaims.remove(*filterKey);
            entry.ReqQuery.remove(*filterKey);
            entry.ReqHeader.remove(*filterKey);
            entry.RespHeader.remove(*filterKey);
        }

        let mut statusCode: i32 = 0;
        let mut timeToResponse: i64 = 0; // nanoseconds
        let mut timeToFirstByte: std::time::Duration = std::time::Duration::default();
        let mut outputBytes: i64 = -1; // -1: unknown output bytes
        let mut headerBytes: i64 = 0;

        if let Some(rr) = response {
            statusCode = rr.StatusCode as i32;
            outputBytes = rr.OutputBytes;
            headerBytes = rr.HeaderBytes;
            timeToResponse = (Timestamp::now() - rr.StartTime).num_nanoseconds().unwrap_or(0);
            timeToFirstByte = rr.TTFB;
        }

        entry.AccessKey = reqInfo.Cred.read().AccessKey.clone();
        entry.ParentUser = reqInfo.Cred.read().ParentUser.clone();

        entry.API.Name = reqInfo.API.clone();
        entry.API.Bucket = reqInfo.BucketName.get();
        entry.API.Object = reqInfo.ObjectName.get();
        entry.API.Objects = Vec::with_capacity(reqInfo.Objects.len());
        for ov in reqInfo.Objects.iter() {
            entry.API.Objects.push(audit::ObjectVersion {
                ObjectName: ov.ObjectName.clone(),
                VersionID: ov.VersionID.clone(),
            });
        }
        entry.API.Status = http::StatusText(statusCode as _).to_string();
        entry.API.StatusCode = statusCode as _;
        entry.API.InputBytes = r.ContentLength;
        entry.API.OutputBytes = outputBytes;
        entry.API.HeaderBytes = headerBytes;
        entry.API.TimeToResponse = timeToResponse.to_string() + "ns";
        entry.API.TimeToResponseInNS = timeToResponse.to_string();
        // We hold the lock, so we cannot call reqInfo.GetTagsMap().
        let mut tags: HashMap<String, serde_json::Value> = HashMap::with_capacity(tagsGuard.len());
        for t in tagsGuard.iter() {
            tags.insert(t.Key.clone(), serde_json::Value::String(t.Val.clone()));
        }
        entry.Tags = tags;
        // ignore cases for ttfb when its zero.
        if !timeToFirstByte.is_zero() {
            entry.API.TimeToFirstByte = timeToFirstByte.as_nanos().to_string() + "ns";
            entry.API.TimeToFirstByteInNS = timeToFirstByte.as_nanos().to_string();
        }
    } else {
        let auditEntry = GetAuditEntry(ctx);
        if let Some(auditEntry) = auditEntry {
            entry = (*auditEntry).clone();
        }
    }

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

// AuditGuard is the Rust form of Go's `defer logger.AuditLog(ctx, w, r, claims, keys...)`.
//
// TECH DEBT (DOS-77 dirty pass): a `scopeguard::defer!` closure holding `&*w` / `&*r` keeps both borrowed for the
// whole handler body (E0502), but a Go defer captures the interface/pointer values, not a borrow. The guard therefore
// keeps lifetime-erased raw pointers to the handler's `w` and `r` (same technique as `ReqPtr` / `HandlerPtrs` in
// cmd/object_handlers). SAFETY: the guard must be a local of the handler that owns `w` and `r` (bind it with
// `let _audit = logger::auditDefer(..);`), so it is dropped before they are; nothing else touches `w`/`r` during Drop.
// The proper fix is to move the audit call into the router/middleware that owns the request and response writer.
pub struct AuditGuard {
    ctx: Ctx,
    w: *mut (dyn http::ResponseWriter + 'static),
    r: *mut http::Request,
    claims: Option<Box<dyn FnOnce(&http::Request) -> HashMap<String, serde_json::Value> + Send>>,
    filterKeys: Vec<String>,
}
// SAFETY: see above; the pointers are only dereferenced in Drop on the handler's own task.
unsafe impl Send for AuditGuard {}
unsafe impl Sync for AuditGuard {}

impl Drop for AuditGuard {
    fn drop(&mut self) {
        // SAFETY: see the type comment; w and r outlive the guard.
        let w: &dyn http::ResponseWriter = unsafe { &*self.w };
        let r: &http::Request = unsafe { &*self.r };
        // claims are computed at drop time (as the former defer closure did): mustGetClaimsFromToken has no side effects.
        let reqClaims = match self.claims.take() {
            Some(f) => f(r),
            None => HashMap::new(),
        };
        let keys: Vec<&str> = self.filterKeys.iter().map(std::string::String::as_str).collect();
        AuditLog(&self.ctx, Some(w), Some(r), reqClaims, &keys);
    }
}

// auditDefer - `defer logger.AuditLog(ctx, w, r, claims(r), filterKeys...)`; bind the result: `let _audit = auditDefer(..);`.
pub fn auditDefer<F>(ctx: &Ctx, w: &mut dyn http::ResponseWriter, r: &mut http::Request, claims: F, filterKeys: &[&str]) -> AuditGuard
where
    F: FnOnce(&http::Request) -> HashMap<String, serde_json::Value> + Send + 'static,
{
    let w: *mut (dyn http::ResponseWriter + 'static) = unsafe { std::mem::transmute::<&mut dyn http::ResponseWriter, *mut (dyn http::ResponseWriter + 'static)>(w) };
    AuditGuard {
        ctx: ctx.clone(),
        w,
        r: r as *mut http::Request,
        claims: Some(Box::new(claims)),
        filterKeys: filterKeys.iter().map(std::string::ToString::to_string).collect(),
    }
}
