//! Audit logging: entry construction from a request/response pair, filtering and delivery.
use s3lite_time::Timestamp;
use crate::common::{audit_targets, ctx, env, system, MemSink, Mode};
use http::{HeaderMap, HeaderValue};
use s3lite_logger::internal::logger::message::audit as message;
use s3lite_logger::internal::logger::{self as logger, AuditCall, HttpHooks, NewReqInfo, ResponseInfo, SetReqInfo};
use std::collections::HashMap;
use std::time::Duration;

fn request_headers() -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert("user-agent", HeaderValue::from_static("mc/2"));
    h.append("x-custom", HeaderValue::from_static("one"));
    h.append("x-custom", HeaderValue::from_static("two"));
    h
}

fn response_headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.insert(*k, HeaderValue::from_static(v));
    }
    h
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
    Some(ResponseInfo { StatusCode: 404, OutputBytes: 120, HeaderBytes: 30, StartTime: Timestamp::now(), TTFB: Duration::from_millis(2) })
}

fn hooks() {
    logger::SetHttpHooks(HttpHooks { DeploymentID: std::sync::Arc::new(|| "dep-9".to_string()), ServerVersion: std::sync::Arc::new(String::new) });
}

fn ctx_with_request_info() -> logger::Ctx {
    let req = NewReqInfo("", "", "", "", "GetObject", "photos", "cat.jpg");
    req.AppendTags("pool", "1");
    SetReqInfo(&ctx(), req)
}

#[test]
fn to_entry_reads_the_request_and_the_response_headers() {
    let _e = env();
    let (req, mut resp) = (request_headers(), response_headers(&[("x-amz-request-id", "REQ1"), ("content-type", "image/jpeg")]));
    // the ETag is quoted on the wire, the entry shows it without the quotes
    resp.insert("etag", HeaderValue::from_static("\"abc\""));
    let claims = HashMap::from([("sub".to_string(), serde_json::json!("u1"))]);
    let e = message::ToEntry(&call(&req, &resp), claims, "dep-1");
    assert_eq!((e.Version.as_str(), e.DeploymentID.as_str()), ("1", "dep-1"));
    assert_eq!(e.RemoteHost, "203.0.113.5", "the client address is the one the caller resolved");
    assert_eq!((e.ReqHost.as_str(), e.ReqPath.as_str()), ("s3.local", "/photos/cat.jpg"));
    assert_eq!(e.UserAgent, "mc/2");
    assert_eq!(e.RequestID, "REQ1");
    assert_eq!((e.ReqQuery["versionId"].as_str(), e.ReqQuery["tag"].as_str()), ("7", "a"));
    assert_eq!(e.ReqHeader["X-Custom"], "one,two", "repeated headers are joined with a comma");
    assert_eq!(e.RespHeader["ETag"], "abc", "the ETag loses its quotes");
    assert_eq!(e.RespHeader["Content-Type"], "image/jpeg");
    assert_eq!(e.ReqClaims["sub"], "u1");
}

#[test]
fn the_entry_constructors_stamp_the_version_and_deployment() {
    let e = message::NewEntry("dep-2");
    assert_eq!((e.Version.as_str(), e.DeploymentID.as_str()), (message::Version, "dep-2"));
    assert!(e.Event.is_empty() && e.Trigger.is_empty());
}

#[test]
fn audit_log_sends_an_incoming_entry_with_the_response_statistics() {
    let _e = env();
    hooks();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let (req, resp) = (request_headers(), response_headers(&[("x-amz-request-id", "R2")]));
    logger::AuditLogWith(&ctx_with_request_info(), Some(&call(&req, &resp)), (HashMap::new(), &[]), response_info());
    let a = sink.audits.lock();
    assert_eq!(a.len(), 1);
    let e = &a[0];
    assert_eq!((e.Trigger.as_str(), e.DeploymentID.as_str()), ("incoming", "dep-9"));
    assert_eq!(e.RemoteHost, "203.0.113.5");
    assert_eq!(e.RequestID, "R2");
    assert_eq!((e.API.Name.as_str(), e.API.Bucket.as_str(), e.API.Object.as_str()), ("GetObject", "photos", "cat.jpg"));
    assert_eq!((e.API.StatusCode, e.API.Status.as_str()), (404, "Not Found"));
    assert_eq!((e.API.InputBytes, e.API.OutputBytes, e.API.HeaderBytes), (11, 120, 30));
    assert_eq!(e.API.TimeToFirstByteInNS, "2000000");
    assert_eq!(e.API.TimeToFirstByte, "2000000ns");
    assert!(e.API.TimeToResponseInNS.parse::<i64>().unwrap() >= 0);
    assert_eq!(e.Tags["pool"], "1");
}

#[test]
fn the_status_text_is_the_one_go_prints() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let (req, resp) = (request_headers(), HeaderMap::new());
    for code in [200_u16, 413, 416, 499] {
        let info = ResponseInfo { StatusCode: code, ..response_info().unwrap() };
        logger::AuditLogWith(&ctx_with_request_info(), Some(&call(&req, &resp)), (HashMap::new(), &[]), Some(info));
    }
    let a = sink.audits.lock();
    let texts: Vec<&str> = a.iter().map(|e| e.API.Status.as_str()).collect();
    assert_eq!(texts, ["OK", "Request Entity Too Large", "Requested Range Not Satisfiable", ""]);
}

#[test]
fn without_response_statistics_the_status_is_empty_and_the_output_unknown() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let (req, resp) = (request_headers(), HeaderMap::new());
    logger::AuditLogWith(&ctx_with_request_info(), Some(&call(&req, &resp)), (HashMap::new(), &[]), None);
    let a = sink.audits.lock();
    assert_eq!(a[0].API.OutputBytes, -1, "-1 marks unknown output bytes");
    assert_eq!(a[0].API.StatusCode, 0);
    assert!(a[0].API.TimeToFirstByte.is_empty(), "a zero TTFB is not reported");
}

#[test]
fn filter_keys_are_removed_from_every_map() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let claims = HashMap::from([("secret".to_string(), serde_json::json!(1)), ("keep".to_string(), serde_json::json!(2))]);
    let mut req = request_headers();
    req.insert("secret", HeaderValue::from_static("x"));
    let resp = response_headers(&[("secret", "y")]);
    logger::AuditLogWith(&ctx_with_request_info(), Some(&call(&req, &resp)), (claims, &["secret", "Secret"]), None);
    let a = sink.audits.lock();
    assert!(!a[0].ReqClaims.contains_key("secret") && a[0].ReqClaims.contains_key("keep"));
    assert!(!a[0].ReqHeader.contains_key("Secret"));
    assert!(!a[0].RespHeader.contains_key("Secret"));
}

#[test]
fn audit_log_without_a_call_sends_the_context_entry() {
    let _e = env();
    hooks();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    logger::AuditLogWith(&ctx(), None, (HashMap::new(), &[]), None);
    let mut entry = message::NewEntry("custom");
    entry.Event = "internal".into();
    let c = logger::SetAuditEntry(&ctx(), std::sync::Arc::new(entry));
    logger::AuditLogWith(&c, None, (HashMap::new(), &[]), None);
    let a = sink.audits.lock();
    assert_eq!((a[0].Version.as_str(), a[0].DeploymentID.as_str()), ("1", "dep-9"), "the default entry takes the hook's deployment ID");
    assert_eq!((a[1].DeploymentID.as_str(), a[1].Event.as_str()), ("custom", "internal"));
    assert_eq!(logger::GetAuditEntry(&c).unwrap().Event, "internal");
}

#[test]
fn audit_log_does_nothing_without_audit_targets() {
    let _e = env();
    logger::SetHttpHooks(HttpHooks { DeploymentID: std::sync::Arc::new(|| -> String { panic!("must not be consulted") }), ServerVersion: std::sync::Arc::new(String::new) });
    let (req, resp) = (request_headers(), HeaderMap::new());
    logger::AuditLogWith(&ctx_with_request_info(), Some(&call(&req, &resp)), (HashMap::new(), &[]), response_info());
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
        logger::AuditLogWith(&ctx(), None, (HashMap::new(), &[]), None);
    }
    let msgs = sys.messages();
    assert_eq!(msgs.len(), 1, "LogOnce de-duplicates the repeated failure: {msgs:?}");
    assert!(msgs[0].contains("Unable to send audit event(s) to the target `audit`"));
}
