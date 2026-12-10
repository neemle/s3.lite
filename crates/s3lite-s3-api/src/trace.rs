//! The trace event of a finished request for the admin trace stream (call type `s3`): published only while someone listens.
//! Bodies are not traced (the old chain traced them only for the small requests; the front knows no recorder).
use crate::call::Call;
use crate::stats::Ended;
use http::HeaderMap;
use s3lite_services::admin_types;
use s3lite_services::internal::{handlers, http as xhttp};
use std::time::Duration;

/// Is anybody tracing S3 calls?
pub(crate) fn wanted(call: &Call) -> bool {
    call.state.tele.trace.num_subscribers(admin_types::TRACE_S3) > 0
}

/// Publishes the event of the request.
pub(crate) fn publish(call: &Call, resp_headers: &HeaderMap, ended: &Ended) {
    if wanted(call) {
        call.state.tele.trace.publish(info(call, resp_headers, ended));
    }
}

fn info(call: &Call, resp_headers: &HeaderMap, ended: &Ended) -> admin_types::TraceInfo {
    let head = &call.head;
    let mut req_headers = head.headers.clone();
    xhttp::hdr::set(&mut req_headers, "Host", &head.host);
    let in_bytes = header_bytes(&req_headers) + ended.in_bytes as isize;
    let latency = call.clock.elapsed();
    let path = if head.url.raw_path.is_empty() { head.url.path.clone() } else { head.url.raw_path.clone() };
    let http = admin_types::TraceHTTPStats {
        req_info: request_info(call, req_headers, &path),
        resp_info: response_info(resp_headers, ended),
        call_stats: call_stats(in_bytes, ended, latency),
    };
    admin_types::TraceInfo {
        trace_type: admin_types::TRACE_S3,
        func_name: format!("s3.{}", call.api()),
        node_name: node_name(call),
        time: call.started,
        duration: latency,
        path: path,
        bytes: in_bytes as i64 + ended.out_bytes as i64,
        http: Some(http),
        ..Default::default()
    }
}

fn request_info(call: &Call, headers: HeaderMap, path: &str) -> admin_types::TraceRequestInfo {
    let head = &call.head;
    admin_types::TraceRequestInfo {
        time: call.started,
        proto: "HTTP/1.1".to_string(),
        method: head.method.to_string(),
        raw_query: head.url.raw_query.clone(),
        client: handlers::get_source_ip(&head.source()),
        headers: headers,
        path: path.to_string(),
        ..Default::default()
    }
}

fn response_info(headers: &HeaderMap, ended: &Ended) -> admin_types::TraceResponseInfo {
    admin_types::TraceResponseInfo {
        time: s3lite_time::Timestamp::now(),
        headers: headers.clone(),
        status_code: i32::from(ended.status),
        ..Default::default()
    }
}

fn call_stats(in_bytes: isize, ended: &Ended, latency: Duration) -> admin_types::TraceCallStats {
    admin_types::TraceCallStats {
        latency: latency,
        input_bytes: in_bytes,
        output_bytes: ended.out_bytes as isize,
        time_to_first_byte: ended.ttfb,
        ..Default::default()
    }
}

fn header_bytes(headers: &HeaderMap) -> isize {
    headers.iter().map(|(k, header_value)| (k.as_str().len() + header_value.len()) as isize).sum()
}

/// The node the request arrived at: the host of the request, the local node name in a distributed deployment.
fn node_name(call: &Call) -> String {
    let runtime = call.host;
    let name = if runtime.node.is_dist_erasure() { runtime.node.local_node_name() } else { call.head.host.clone() };
    let Some((host, port)) = name.rsplit_once(':') else { return name };
    if !["80", "443"].contains(&port) {
        return name;
    }
    if host.contains(':') && !(host.starts_with('[') && host.ends_with(']')) {
        return name;
    }
    host.trim_start_matches('[').trim_end_matches(']').to_string()
}

#[cfg(test)]
mod tests;
