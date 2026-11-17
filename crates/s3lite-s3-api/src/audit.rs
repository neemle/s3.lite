//! The audit log of the S3 front: one entry per request, written when the response ended, with the fields the audit
//! targets always got (API name, bucket, object, status, bytes, timings, request and response headers, token claims).
//! The old handlers wrote it with `auditDefer` at the top of each handler; no operation of s3s does, so the front does it
//! once for all of them.
use crate::call::Call;
use crate::stats::Ended;
use http::HeaderMap;
use s3lite_services::cmd::{mustGetClaimsFromTokenWith, AuthCtx};
use s3lite_services::internal::logger;
use s3lite_services::vendor::net_http::{BufferedResponseWriter, Header};

/// Is any audit target configured? (Nothing is built for the entry when there is none.)
pub(crate) fn enabled() -> bool {
    !logger::AuditTargets().is_empty()
}

/// Sends the entry of the finished request to the audit targets.
pub(crate) fn log(call: &Call, headers: &HeaderMap, ended: &Ended) {
    if !enabled() {
        return;
    }
    let claims = mustGetClaimsFromTokenWith(&AuthCtx::of(call.state), &call.shim);
    let writer = response_writer(headers, ended.status);
    let info = logger::ResponseInfo {
        StatusCode: ended.status,
        OutputBytes: ended.out_bytes as i64,
        HeaderBytes: ended.header_bytes as i64,
        StartTime: ended.started,
        TTFB: ended.ttfb,
    };
    logger::AuditLogWith(&call.context(), Some(&writer), Some(&call.shim), (claims, &[]), Some(info));
}

/// The response as the entry reads it: its headers (the request id among them) and its status.
fn response_writer(headers: &HeaderMap, status: u16) -> BufferedResponseWriter {
    let mut map = Header::new();
    for (name, value) in headers {
        map.AddBytes(name.as_str(), value.as_bytes());
    }
    BufferedResponseWriter { HeaderMap: map, Code: i32::from(status), Body: Vec::new(), wroteHeader: true, Flushed: false }
}
