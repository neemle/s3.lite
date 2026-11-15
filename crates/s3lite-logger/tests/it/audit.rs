//! Audit logging: entry construction from a request/response pair, filtering, delivery and the defer guard.
use crate::common::{audit_targets, ctx, env, system, MemSink, Mode};
use anyhow::Result;
use s3lite_gostd::vendor::net_http::{self as http, Header, NewRequest, Request, ResponseWriter};
use s3lite_kernel::domain::kernel::gotime;
use s3lite_logger::internal::logger::message::audit as message;
use s3lite_logger::internal::logger::{self as logger, HttpHooks, NewReqInfo, ResponseInfo, SetReqInfo};
use std::collections::HashMap;
use std::time::Duration;

/// A response writer that only has a header (what the audit entry reads).
#[derive(Default)]
struct W {
    header: Header,
}

impl ResponseWriter for W {
    fn Header(&mut self) -> &mut Header {
        &mut self.header
    }
    fn Write(&mut self, b: &[u8]) -> Result<usize> {
        Ok(b.len())
    }
    fn WriteHeader(&mut self, _code: i32) {}
    fn HeaderSnapshot(&self) -> Option<Header> {
        Some(self.header.clone())
    }
}

fn request() -> Request {
    let mut r = NewRequest("GET", "http://s3.local/photos/cat.jpg?versionId=7&tag=a", Vec::<u8>::new()).unwrap();
    r.Header.Set("User-Agent", "mc/2");
    r.Header.Set("X-Custom", "one");
    r.Header.Add("X-Custom", "two");
    r.ContentLength = 11;
    r
}

fn hooks() {
    logger::SetHttpHooks(HttpHooks {
        DeploymentID: || "dep-9".to_string(),
        ServerVersion: String::new,
        SourceIP: |_| "203.0.113.5".to_string(),
        Response: |_| {
            Some(ResponseInfo {
                StatusCode: 404,
                OutputBytes: 120,
                HeaderBytes: 30,
                StartTime: gotime::Now(),
                TTFB: Duration::from_millis(2),
            })
        },
    });
}

fn ctx_with_request_info() -> logger::Context {
    let req = NewReqInfo("", "", "", "", "GetObject", "photos", "cat.jpg");
    req.AppendTags("pool", "1");
    SetReqInfo(ctx(), req)
}

#[test]
fn to_entry_reads_the_request_and_the_response_headers() {
    let _e = env();
    logger::SetHttpHooks(HttpHooks { DeploymentID: String::new, ServerVersion: String::new, SourceIP: |_| "198.51.100.2".to_string(), Response: |_| None });
    let mut w = W::default();
    w.header.Set("x-amz-request-id", "REQ1");
    // the server writes ETag under its exact (non-canonical) spelling
    w.header.0.insert("ETag".to_string(), vec!["\"abc\"".to_string()]);
    w.header.Set("Content-Type", "image/jpeg");
    let claims = HashMap::from([("sub".to_string(), serde_json::json!("u1"))]);
    let e = message::ToEntry(&w, &request(), claims, "dep-1");
    assert_eq!((e.Version.as_str(), e.DeploymentID.as_str()), ("1", "dep-1"));
    assert_eq!(e.RemoteHost, "198.51.100.2", "the client address comes from the SourceIP hook");
    assert_eq!(e.ReqPath, "/photos/cat.jpg");
    assert_eq!(e.UserAgent, "mc/2");
    assert_eq!(e.RequestID, "REQ1");
    assert_eq!(e.ReqQuery["versionId"], "7");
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
    let mut w = W::default();
    w.header.Set("x-amz-request-id", "R2");
    logger::AuditLog(&ctx_with_request_info(), Some(&w), Some(&request()), HashMap::new(), &[]);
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
fn without_response_statistics_the_status_is_empty_and_the_output_unknown() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    logger::AuditLog(&ctx_with_request_info(), Some(&W::default()), Some(&request()), HashMap::new(), &[]);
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
    let mut r = request();
    r.Header.Set("secret", "x");
    let mut w = W::default();
    w.header.Set("secret", "y");
    logger::AuditLog(&ctx_with_request_info(), Some(&w), Some(&r), claims, &["secret", "Secret"]);
    let a = sink.audits.lock();
    assert!(!a[0].ReqClaims.contains_key("secret") && a[0].ReqClaims.contains_key("keep"));
    assert!(!a[0].ReqHeader.contains_key("Secret"));
    assert!(!a[0].RespHeader.contains_key("Secret"));
}

#[test]
fn audit_log_without_request_or_writer_sends_the_context_entry() {
    let _e = env();
    hooks();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    logger::AuditLog(&ctx(), None, None, HashMap::new(), &[]);
    let mut entry = message::NewEntry("custom");
    entry.Event = "internal".into();
    let c = logger::SetAuditEntry(&ctx(), std::sync::Arc::new(entry));
    logger::AuditLog(&c, None, None, HashMap::new(), &[]);
    let a = sink.audits.lock();
    assert_eq!((a[0].Version.as_str(), a[0].DeploymentID.as_str()), ("1", "dep-9"), "the default entry takes the hook's deployment ID");
    assert_eq!((a[1].DeploymentID.as_str(), a[1].Event.as_str()), ("custom", "internal"));
    assert_eq!(logger::GetAuditEntry(&c).unwrap().Event, "internal");
}

#[test]
fn audit_log_does_nothing_without_audit_targets() {
    let _e = env();
    logger::SetHttpHooks(HttpHooks {
        DeploymentID: || panic!("must not be consulted"),
        ServerVersion: String::new,
        SourceIP: |_| panic!("must not be consulted"),
        Response: |_| panic!("must not be consulted"),
    });
    logger::AuditLog(&ctx_with_request_info(), Some(&W::default()), Some(&request()), HashMap::new(), &[]);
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
        logger::AuditLog(&ctx(), None, None, HashMap::new(), &[]);
    }
    let msgs = sys.messages();
    assert_eq!(msgs.len(), 1, "LogOnce de-duplicates the repeated failure: {msgs:?}");
    assert!(msgs[0].contains("Unable to send audit event(s) to the target `audit`"));
}

#[test]
fn the_audit_guard_logs_when_it_is_dropped_and_computes_the_claims_then() {
    let _e = env();
    let sink = MemSink::http("audit");
    audit_targets(&[&sink]);
    let mut w = W::default();
    let mut r = request();
    {
        let _g = logger::auditDefer(&ctx_with_request_info(), &mut w, &mut r, |_r| HashMap::from([("late".to_string(), serde_json::json!(true))]), &[]);
        assert!(sink.audits.lock().is_empty(), "nothing is logged before the guard drops");
    }
    let a = sink.audits.lock();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].ReqClaims["late"], true);
    let _ = http::StatusText(200);
}
