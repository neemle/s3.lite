//! Audit logging: entry construction from a request/response pair, filtering and delivery.
use s3lite_time::Timestamp;
use crate::common::{audit_targets, ctx, env, system, MemSink, Mode};
use http::{HeaderMap, HeaderValue};
use s3lite_logger::internal::logger::message::audit as message;
use s3lite_logger::internal::logger::{self as logger, AuditCall, HttpHooks, new_req_info, RequestOrigin, ResponseInfo, set_req_info};
use std::collections::HashMap;
use std::time::Duration;

fn request_headers() -> HeaderMap {
    let mut dir = HeaderMap::new();
    dir.insert("user-agent", HeaderValue::from_static("mc/2"));
    dir.append("x-custom", HeaderValue::from_static("one"));
    dir.append("x-custom", HeaderValue::from_static("two"));
    dir
}

fn response_headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut dir = HeaderMap::new();
    for (k, value) in pairs {
        dir.insert(*k, HeaderValue::from_static(value));
    }
    dir
}

fn call<'a>(request_headers: &'a HeaderMap, response_headers: &'a HeaderMap) -> AuditCall<'a> {
    AuditCall {
        host: "s3.local",
        path: "/photos/cat.jpg",
        raw_query: "versionId=7&tag=a",
        remote_host: "203.0.113.5",
        content_length: 11,
        request_headers,
        response_headers,
    }
}

fn response_info() -> Option<ResponseInfo> {
    Some(ResponseInfo { status_code: 404, output_bytes: 120, header_bytes: 30, start_time: Timestamp::now(), ttfb: Duration::from_millis(2) })
}

fn hooks() {
    logger::set_http_hooks(HttpHooks { deployment_id: std::sync::Arc::new(|| "dep-9".to_string()), server_version: std::sync::Arc::new(String::new) });
}

fn ctx_with_request_info() -> logger::Ctx {
    let request = new_req_info(&RequestOrigin { api: "GetObject", ..Default::default() }, "photos", "cat.jpg");
    request.append_tags("pool", "1");
    set_req_info(&ctx(), request)
}

#[test]
fn to_entry_reads_the_request_and_the_response_headers() {
    let _e = env();
    let (request, mut response) = (request_headers(), response_headers(&[("x-amz-request-id", "REQ1"), ("content-type", "image/jpeg")]));
    // the ETag is quoted on the wire, the entry shows it without the quotes
    response.insert("etag", HeaderValue::from_static("\"abc\""));
    let claims = HashMap::from([("sub".to_string(), serde_json::json!("u1"))]);
    let entry = message::to_entry(&call(&request, &response), claims, "dep-1");
    assert_eq!((entry.version.as_str(), entry.deployment_id.as_str()), ("1", "dep-1"));
    assert_eq!(entry.remote_host, "203.0.113.5", "the client address is the one the caller resolved");
    assert_eq!((entry.req_host.as_str(), entry.req_path.as_str()), ("s3.local", "/photos/cat.jpg"));
    assert_eq!(entry.user_agent, "mc/2");
    assert_eq!(entry.request_id, "REQ1");
    assert_eq!((entry.req_query["versionId"].as_str(), entry.req_query["tag"].as_str()), ("7", "a"));
    assert_eq!(entry.req_header["X-Custom"], "one,two", "repeated headers are joined with a comma");
    assert_eq!(entry.resp_header["ETag"], "abc", "the ETag loses its quotes");
    assert_eq!(entry.resp_header["Content-Type"], "image/jpeg");
    assert_eq!(entry.req_claims["sub"], "u1");
}

#[test]
fn the_entry_constructors_stamp_the_version_and_deployment() {
    let entry = message::new_entry("dep-2");
    assert_eq!((entry.version.as_str(), entry.deployment_id.as_str()), (message::VERSION, "dep-2"));
    assert!(entry.event.is_empty() && entry.trigger.is_empty());
}

#[test]
fn audit_log_sends_an_incoming_entry_with_the_response_statistics() {
    let _e = env();
    hooks();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let (request, response) = (request_headers(), response_headers(&[("x-amz-request-id", "R2")]));
    logger::audit_log_with(&ctx_with_request_info(), Some(&call(&request, &response)), (HashMap::new(), &[]), response_info());
    let audits = sink.audits.lock();
    assert_eq!(audits.len(), 1);
    let entry = &audits[0];
    assert_eq!((entry.trigger.as_str(), entry.deployment_id.as_str()), ("incoming", "dep-9"));
    assert_eq!(entry.remote_host, "203.0.113.5");
    assert_eq!(entry.request_id, "R2");
    assert_eq!((entry.api.name.as_str(), entry.api.bucket.as_str(), entry.api.object.as_str()), ("GetObject", "photos", "cat.jpg"));
    assert_eq!((entry.api.status_code, entry.api.status.as_str()), (404, "Not Found"));
    assert_eq!((entry.api.input_bytes, entry.api.output_bytes, entry.api.header_bytes), (11, 120, 30));
    assert_eq!(entry.api.time_to_first_byte_in_ns, "2000000");
    assert_eq!(entry.api.time_to_first_byte, "2000000ns");
    assert!(entry.api.time_to_response_in_ns.parse::<i64>().unwrap() >= 0);
    assert_eq!(entry.tags["pool"], "1");
}

#[test]
fn the_status_text_is_the_one_go_prints() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let (request, response) = (request_headers(), HeaderMap::new());
    for code in [200_u16, 413, 414, 416, 499] {
        let info = ResponseInfo { status_code: code, ..response_info().unwrap() };
        logger::audit_log_with(&ctx_with_request_info(), Some(&call(&request, &response)), (HashMap::new(), &[]), Some(info));
    }
    let audits = sink.audits.lock();
    let texts: Vec<&str> = audits.iter().map(|entry| entry.api.status.as_str()).collect();
    assert_eq!(texts, ["OK", "Request Entity Too Large", "Request URI Too Long", "Requested Range Not Satisfiable", ""]);
}

#[test]
fn without_response_statistics_the_status_is_empty_and_the_output_unknown() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let (request, response) = (request_headers(), HeaderMap::new());
    logger::audit_log_with(&ctx_with_request_info(), Some(&call(&request, &response)), (HashMap::new(), &[]), None);
    let audits = sink.audits.lock();
    assert_eq!(audits[0].api.output_bytes, -1, "-1 marks unknown output bytes");
    assert_eq!(audits[0].api.status_code, 0);
    assert!(audits[0].api.time_to_first_byte.is_empty(), "a zero TTFB is not reported");
}

#[test]
fn filter_keys_are_removed_from_every_map() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let claims = HashMap::from([("secret".to_string(), serde_json::json!(1)), ("keep".to_string(), serde_json::json!(2))]);
    let mut request = request_headers();
    request.insert("secret", HeaderValue::from_static("x"));
    let response = response_headers(&[("secret", "y")]);
    logger::audit_log_with(&ctx_with_request_info(), Some(&call(&request, &response)), (claims, &["secret", "Secret"]), None);
    let audits = sink.audits.lock();
    assert!(!audits[0].req_claims.contains_key("secret") && audits[0].req_claims.contains_key("keep"));
    assert!(!audits[0].req_header.contains_key("Secret"));
    assert!(!audits[0].resp_header.contains_key("Secret"));
}

#[test]
fn audit_log_without_a_call_sends_the_context_entry() {
    let _e = env();
    hooks();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    logger::audit_log_with(&ctx(), None, (HashMap::new(), &[]), None);
    let mut entry = message::new_entry("custom");
    entry.event = "internal".into();
    let test_set_audit_entry = logger::set_audit_entry(&ctx(), std::sync::Arc::new(entry));
    logger::audit_log_with(&test_set_audit_entry, None, (HashMap::new(), &[]), None);
    let audits = sink.audits.lock();
    assert_eq!((audits[0].version.as_str(), audits[0].deployment_id.as_str()), ("1", "dep-9"), "the default entry takes the hook's deployment ID");
    assert_eq!((audits[1].deployment_id.as_str(), audits[1].event.as_str()), ("custom", "internal"));
    assert_eq!(logger::get_audit_entry(&test_set_audit_entry).event, "internal");
}

#[test]
fn audit_log_does_nothing_without_audit_targets() {
    let _e = env();
    logger::set_http_hooks(HttpHooks { deployment_id: std::sync::Arc::new(|| -> String { panic!("must not be consulted") }), server_version: std::sync::Arc::new(String::new) });
    let (request, response) = (request_headers(), HeaderMap::new());
    logger::audit_log_with(&ctx_with_request_info(), Some(&call(&request, &response)), (HashMap::new(), &[]), response_info());
}

#[test]
fn a_failing_audit_target_is_reported_once_on_the_system_targets() {
    let _e = env();
    let bad = MemSink::http("audit");
    bad.set_mode(Mode::Fail);
    let sys = MemSink::http("sys");
    audit_targets(&[&bad]);
    system(&[&sys]);
    for _ in 0..3 {
        logger::audit_log_with(&ctx(), None, (HashMap::new(), &[]), None);
    }
    let msgs = sys.messages();
    assert_eq!(msgs.len(), 1, "LogOnce de-duplicates the repeated failure: {msgs:?}");
    assert!(msgs[0].contains("Unable to send audit event(s) to the target `audit`"));
}

#[test]
fn a_reply_without_a_first_byte_time_leaves_the_time_to_first_byte_empty() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let (request, response) = (request_headers(), HeaderMap::new());
    let info = ResponseInfo { ttfb: Duration::ZERO, ..response_info().unwrap() };
    logger::audit_log_with(&ctx_with_request_info(), Some(&call(&request, &response)), (HashMap::new(), &[]), Some(info));
    let audits = sink.audits.lock();
    assert_eq!((audits[0].api.time_to_first_byte.as_str(), audits[0].api.time_to_first_byte_in_ns.as_str()), ("", ""));
    assert!(audits[0].api.time_to_response.ends_with("ns"));
}

#[test]
fn the_objects_of_a_multi_object_request_are_listed_in_the_entry() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let request_info = logger::ReqInfo {
        objects: vec![
            logger::ObjectVersion { object_name: "a".into(), version_id: "v1".into() },
            logger::ObjectVersion { object_name: "b".into(), version_id: String::new() },
        ],
        ..new_req_info(&RequestOrigin { api: "DeleteMultipleObjects", ..Default::default() }, "photos", "")
    };
    let (request, response) = (request_headers(), HeaderMap::new());
    logger::audit_log_with(&set_req_info(&ctx(), request_info), Some(&call(&request, &response)), (HashMap::new(), &[]), None);
    let audits = sink.audits.lock();
    let objects: Vec<(&str, &str)> = audits[0].api.objects.iter().map(|item| (item.object_name.as_str(), item.version_id.as_str())).collect();
    assert_eq!(objects, [("a", "v1"), ("b", "")]);
}
