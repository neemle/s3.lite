//! The audit log of the S3 front: one entry per request, written when the response ended, with the fields the audit
//! targets always got (API name, bucket, object, status, bytes, timings, request and response headers, token claims).
//! The old handlers wrote it with `auditDefer` at the top of each handler; no operation of s3s does, so the front does it
//! once for all of them.
use crate::call::Call;
use crate::stats::Ended;
use http::HeaderMap;
use s3lite_services::cmd::{must_get_claims_from_head_with, AuthCtx};
use s3lite_services::internal::logger;

/// Is any audit target configured? (Nothing is built for the entry when there is none.)
pub(crate) fn enabled() -> bool {
    !logger::audit_targets().is_empty()
}

/// Sends the entry of the finished request to the audit targets.
pub(crate) fn log(call: &Call, headers: &HeaderMap, ended: &Ended) {
    if !enabled() {
        return;
    }
    let claims = must_get_claims_from_head_with(&AuthCtx::of(call.state), &call.head);
    let info = logger::ResponseInfo {
        status_code: ended.status,
        output_bytes: ended.out_bytes as i64,
        header_bytes: ended.header_bytes as i64,
        start_time: ended.started,
        ttfb: ended.ttfb,
    };
    logger::audit_log_with(&call.context(), Some((&call.head, headers)), (claims, &[]), Some(info));
}
