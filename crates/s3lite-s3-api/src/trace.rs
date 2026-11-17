//! The trace event of a finished request for `mc admin trace` (call type `s3`): published only while someone listens.
//! Bodies are not traced (the old chain traced them only for the small requests; the front knows no recorder).
use crate::call::Call;
use crate::stats::Ended;
use http::HeaderMap;
use s3lite_services::admin_types;
use s3lite_services::internal::{handlers, http as xhttp};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Is anybody tracing S3 calls?
pub(crate) fn wanted(call: &Call) -> bool {
    call.state.tele.trace.NumSubscribers(admin_types::TraceS3) > 0
}

/// Publishes the event of the request.
pub(crate) fn publish(call: &Call, resp_headers: &HeaderMap, ended: &Ended) {
    if wanted(call) {
        call.state.tele.trace.Publish(info(call, resp_headers, ended));
    }
}

fn info(call: &Call, resp_headers: &HeaderMap, ended: &Ended) -> admin_types::TraceInfo {
    let head = &call.head;
    let mut req_headers = head.headers.clone();
    xhttp::hdr::set(&mut req_headers, "Host", &head.host);
    let in_bytes = header_bytes(&req_headers) + ended.in_bytes as isize;
    let latency = call.clock.elapsed();
    let path = if head.url.RawPath.is_empty() { head.url.Path.clone() } else { head.url.RawPath.clone() };
    let http = admin_types::TraceHTTPStats {
        ReqInfo: request_info(call, req_headers, &path),
        RespInfo: response_info(resp_headers, ended),
        CallStats: call_stats(in_bytes, ended, latency),
    };
    admin_types::TraceInfo {
        TraceType: admin_types::TraceS3,
        FuncName: format!("s3.{}", call.api()),
        NodeName: node_name(call),
        Time: call.started,
        Duration: latency,
        Path: path,
        Bytes: in_bytes as i64 + ended.out_bytes as i64,
        HTTP: Some(http),
        ..Default::default()
    }
}

fn request_info(call: &Call, headers: HeaderMap, path: &str) -> admin_types::TraceRequestInfo {
    let head = &call.head;
    admin_types::TraceRequestInfo {
        Time: call.started,
        Proto: "HTTP/1.1".to_string(),
        Method: head.method.to_string(),
        RawQuery: head.url.RawQuery.clone(),
        Client: handlers::GetSourceIP(&head.source()),
        Headers: headers,
        Path: path.to_string(),
        ..Default::default()
    }
}

fn response_info(headers: &HeaderMap, ended: &Ended) -> admin_types::TraceResponseInfo {
    admin_types::TraceResponseInfo {
        Time: s3lite_time::Timestamp::now(),
        Headers: headers.clone(),
        StatusCode: i32::from(ended.status),
        ..Default::default()
    }
}

fn call_stats(in_bytes: isize, ended: &Ended, latency: Duration) -> admin_types::TraceCallStats {
    admin_types::TraceCallStats {
        Latency: latency,
        InputBytes: in_bytes,
        OutputBytes: ended.out_bytes as isize,
        TimeToFirstByte: ended.ttfb,
        ..Default::default()
    }
}

fn header_bytes(h: &HeaderMap) -> isize {
    h.iter().map(|(k, v)| (k.as_str().len() + v.len()) as isize).sum()
}

/// The node the request arrived at: the host of the request, the local node name in a distributed deployment.
fn node_name(call: &Call) -> String {
    let rt = &call.state.rt;
    let name = if rt.is_dist_erasure.load(Ordering::SeqCst) { rt.local_node_name.read().clone() } else { call.head.host.clone() };
    match name.rsplit_once(':') {
        Some((host, "443" | "80")) if !host.contains(':') || (host.starts_with('[') && host.ends_with(']')) => {
            host.trim_start_matches('[').trim_end_matches(']').to_string()
        }
        _ => name,
    }
}
