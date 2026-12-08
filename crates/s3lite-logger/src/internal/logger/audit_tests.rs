use super::{
    AuditCall, Ctx, ResponseInfo, Timestamp, audit, fill_api, get_audit_entry, incoming_entry, set_audit_entry,
    status_text,
};
use crate::internal::auth::Credentials;
use crate::internal::logger::{ObjectVersion, ReqInfo, RequestOrigin, new_req_info, set_req_info};
use http::{HeaderMap, HeaderValue};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[test]
fn incoming_audit_records_keep_request_fields_and_filter_selected_values() {
    let request = new_req_info(
        &RequestOrigin {
            api: "GetObject",
            ..Default::default()
        },
        "archive",
        "daily/report",
    );
    request.set_cred(Credentials {
        access_key: "archive-reader".into(),
        parent_user: "archive-team".into(),
        ..Default::default()
    });
    request.append_tags("part", "primary");
    let ctx = set_req_info(&Ctx::background(), request);
    let (headers, response) = audit_headers();
    let call = AuditCall {
        host: "objects.example",
        path: "/archive/daily/report",
        raw_query: "token=removed&part=1&part=2",
        remote_host: "192.0.2.10",
        content_length: 0,
        request_headers: &headers,
        response_headers: &response,
    };
    let claims = [
        ("sub".into(), json!("archive-reader")),
        ("token".into(), json!("removed")),
    ]
    .into();

    let entry = incoming_entry(&ctx, &call, (claims, &["Authorization", "token"]), None);

    assert_incoming_fields(&entry);
}

fn audit_headers() -> (HeaderMap, HeaderMap) {
    let mut headers = HeaderMap::new();
    headers.insert("authorization", HeaderValue::from_static("removed"));
    headers.append("x-archive-label", HeaderValue::from_static("daily"));
    headers.append("x-archive-label", HeaderValue::from_static("monthly"));
    headers.insert("user-agent", HeaderValue::from_static("archive-client"));
    let mut response = HeaderMap::new();
    response.insert("etag", HeaderValue::from_static("\"file-digest\""));
    response.insert("x-amz-request-id", HeaderValue::from_static("get-42"));
    (headers, response)
}

fn assert_incoming_fields(entry: &audit::Entry) {
    assert_eq!(entry.trigger, "incoming");
    assert_eq!(entry.remote_host, "192.0.2.10");
    assert_eq!(entry.req_host, "objects.example");
    assert_eq!(entry.req_path, "/archive/daily/report");
    assert_eq!(entry.user_agent, "archive-client");
    assert_eq!(entry.request_id, "get-42");
    assert_eq!(entry.access_key, "archive-reader");
    assert_eq!(entry.parent_user, "archive-team");
    assert_eq!(entry.tags["part"], json!("primary"));
    assert_eq!(entry.req_header["X-Archive-Label"], "daily,monthly");
    assert_eq!(entry.req_query["part"], "1,2");
    assert_eq!(entry.req_claims["sub"], json!("archive-reader"));
    assert_eq!(entry.resp_header["ETag"], "file-digest");
    assert!(!entry.req_claims.contains_key("token"));
    assert!(!entry.req_query.contains_key("token"));
    assert!(!entry.req_header.contains_key("Authorization"));
    assert_eq!(entry.api.name, "GetObject");
    assert_eq!(entry.api.bucket, "archive");
    assert_eq!(entry.api.object, "daily/report");
    assert_eq!(entry.api.output_bytes, -1);
}

#[test]
fn audit_response_records_status_sizes_timing_and_object_versions() {
    let mut request = ReqInfo {
        api: "DeleteObjects".into(),
        ..Default::default()
    };
    request.objects.push(ObjectVersion {
        object_name: "daily/one".into(),
        version_id: "version-1".into(),
    });
    let mut entry = audit::Entry::default();

    fill_api(&mut entry, &request, 16, Some(response_info(Duration::from_nanos(47))));

    assert_eq!(entry.api.status_code, 206);
    assert_eq!(entry.api.status, "Partial Content");
    assert_eq!(
        (entry.api.input_bytes, entry.api.header_bytes, entry.api.output_bytes),
        (16, 64, 512)
    );
    assert_eq!(entry.api.time_to_first_byte, "47ns");
    assert_eq!(entry.api.time_to_first_byte_in_ns, "47");
    assert_eq!(
        entry.api.time_to_response,
        format!("{}ns", entry.api.time_to_response_in_ns)
    );
    assert_eq!(entry.api.objects[0].object_name, "daily/one");
    assert_eq!(entry.api.objects[0].version_id, "version-1");
}

#[test]
fn audit_response_leaves_a_zero_time_to_first_byte_absent() {
    let mut zero_ttfb = audit::Entry::default();
    fill_api(
        &mut zero_ttfb,
        &ReqInfo::default(),
        0,
        Some(response_info(Duration::ZERO)),
    );
    assert!(zero_ttfb.api.time_to_first_byte.is_empty());
}

fn response_info(ttfb: Duration) -> ResponseInfo {
    ResponseInfo {
        status_code: 206,
        output_bytes: 512,
        header_bytes: 64,
        start_time: Timestamp::now(),
        ttfb,
    }
}

#[test]
fn audit_status_preserves_the_reference_reason_phrases() {
    assert_eq!(status_text(413), "Request Entity Too Large");
    assert_eq!(status_text(414), "Request URI Too Long");
    assert_eq!(status_text(416), "Requested Range Not Satisfiable");
    assert_eq!(status_text(599), "");
}

#[test]
fn an_audit_context_keeps_its_entry_and_an_empty_context_creates_one() {
    let background = Ctx::background();
    let entry = Arc::new(audit::Entry {
        trigger: "internal".into(),
        ..Default::default()
    });
    let ctx = set_audit_entry(&background, entry.clone());

    assert!(Arc::ptr_eq(&get_audit_entry(&ctx), &entry));
    let fresh = get_audit_entry(&background);
    assert_eq!(fresh.version, "1");
    assert!(fresh.trigger.is_empty());
}
