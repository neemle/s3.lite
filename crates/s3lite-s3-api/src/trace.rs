//! The trace event of a finished request for `mc admin trace` (call type `s3`): published only while someone listens.
//! Bodies are not traced (the old chain traced them only for the small requests; the front knows no recorder).
use crate::call::Call;
use crate::stats::Ended;
use http::HeaderMap;
use s3lite_services::admin_types;
use s3lite_services::internal::logger;
use s3lite_services::vendor::net_http::Header;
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
    let shim = &call.shim;
    let mut req_headers = shim.Header.Clone();
    req_headers.Set("Host", &shim.Host);
    let in_bytes = header_bytes(&req_headers) + ended.in_bytes as isize;
    let latency = call.clock.elapsed();
    let path = if shim.URL.RawPath.is_empty() { shim.URL.Path.clone() } else { shim.URL.RawPath.clone() };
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

fn request_info(call: &Call, headers: Header, path: &str) -> admin_types::TraceRequestInfo {
    let shim = &call.shim;
    admin_types::TraceRequestInfo {
        Time: call.started,
        Proto: "HTTP/1.1".to_string(),
        Method: shim.Method.clone(),
        RawQuery: shim.URL.RawQuery.clone(),
        Client: logger::SourceIP(shim),
        Headers: headers,
        Path: path.to_string(),
        ..Default::default()
    }
}

fn response_info(headers: &HeaderMap, ended: &Ended) -> admin_types::TraceResponseInfo {
    admin_types::TraceResponseInfo {
        Time: s3lite_time::Timestamp::now(),
        Headers: shim_headers(headers),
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

fn header_bytes(h: &Header) -> isize {
    h.iter().map(|(k, v)| (k.len() + v.len()) as isize).sum()
}

fn shim_headers(h: &HeaderMap) -> Header {
    let mut out = Header::new();
    for (name, value) in h {
        out.AddBytes(name.as_str(), value.as_bytes());
    }
    out
}

/// The node the request arrived at: the host of the request, the local node name in a distributed deployment.
fn node_name(call: &Call) -> String {
    let rt = &call.state.rt;
    let name = if rt.is_dist_erasure.load(Ordering::SeqCst) { rt.local_node_name.read().clone() } else { call.shim.Host.clone() };
    match name.rsplit_once(':') {
        Some((host, "443" | "80")) if !host.contains(':') || (host.starts_with('[') && host.ends_with(']')) => {
            host.trim_start_matches('[').trim_end_matches(']').to_string()
        }
        _ => name,
    }
}
