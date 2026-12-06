//! The response headers a read adds: the `response-*` query overrides, the replication state of a deleted version and
//! the server-side-encryption headers of an encrypted object.
use super::*;
use s3lite_services::internal::bucket::replication;

#[tokio::test]
async fn a_false_replication_marker_does_not_make_a_read_trusted() {
    let (request, _) = crate::doubles_tests::request(
        "HeadObject", ("records", "archive"), http::Method::HEAD, "/records/archive",
        crate::doubles_tests::headers(&[(xhttp::SRV_SOURCE_REPLICATION_REQUEST.get(), "false")]),
        (), crate::doubles_tests::ScriptedObjects::default(),
    );
    let mut context = Cx::of(&request);

    assert!(!trust_replication_of(&mut context, "records", "archive").await);
    assert!(!context.head.headers.contains_key(xhttp::SRV_SOURCE_REPLICATION_REQUEST.get()));
}

fn shown<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

#[test]
fn a_header_is_stored_under_its_lowercase_name() {
    let mut sent = HeaderMap::new();
    put(&mut sent, "X-Amz-Example-Header", "one");
    assert_eq!(shown(&sent, "x-amz-example-header"), Some("one"));
    assert_eq!(sent.iter().count(), 1);
}

#[test]
fn a_name_http_cannot_carry_is_left_out() {
    let mut sent = HeaderMap::new();
    put(&mut sent, "Bad Name", "one");
    assert!(sent.is_empty(), "a header name with a space is no header at all");
}

#[test]
fn a_value_http_cannot_carry_is_left_out() {
    let mut sent = HeaderMap::new();
    put(&mut sent, "X-Amz-Example-Header", "line\nbreak");
    assert!(sent.is_empty(), "a value with a newline is no header value");
}

#[test]
fn a_response_override_replaces_the_stored_header() {
    let mut form = s3lite_urlkit::Values::new();
    form.add_entry("response-content-type", "text/plain");
    let mut sent = HeaderMap::new();
    response_overrides(&mut sent, &form);
    assert_eq!(shown(&sent, "Content-Type"), Some("text/plain"));
}

#[test]
fn the_override_parameter_is_matched_without_regard_to_case() {
    let mut form = s3lite_urlkit::Values::new();
    form.add_entry("Response-Content-Encoding", "gzip");
    let mut sent = HeaderMap::new();
    response_overrides(&mut sent, &form);
    assert_eq!(shown(&sent, "Content-Encoding"), Some("gzip"));
}

#[test]
fn several_values_of_one_override_parameter_are_answered_joined() {
    let mut form = s3lite_urlkit::Values::new();
    form.add_entry("response-content-type", "text/plain");
    form.add_entry("response-content-type", "text/html");
    let mut sent = HeaderMap::new();
    response_overrides(&mut sent, &form);
    assert_eq!(shown(&sent, "Content-Type"), Some("text/plain,text/html"), "the query repeated the parameter, so both values go out in one header");
}

#[test]
fn a_query_parameter_that_is_not_an_override_changes_no_header() {
    let mut form = s3lite_urlkit::Values::new();
    form.add_entry("response-content-typo", "text/plain");
    form.add_entry("versionId", "v-9");
    let mut sent = HeaderMap::new();
    response_overrides(&mut sent, &form);
    assert!(sent.is_empty(), "only the six response-* parameters of the table are overrides");
}

#[test]
fn every_parameter_of_the_override_table_reaches_its_response_header() {
    let mut form = s3lite_urlkit::Values::new();
    for (parameter, _) in RESPONSE_OVERRIDES {
        form.add_entry(parameter, "one");
    }
    let mut sent = HeaderMap::new();
    response_overrides(&mut sent, &form);
    for (_, header) in RESPONSE_OVERRIDES {
        assert_eq!(shown(&sent, header), Some("one"), "{header} is set by its response-* parameter");
    }
    assert_eq!(sent.len(), RESPONSE_OVERRIDES.len());
}

fn deleted(replication_status: &str, purge_status: &str, version_id: &str) -> ObjectInfo {
    ObjectInfo {
        delete_marker: true,
        version_id: version_id.to_string(),
        replication_status: replication::StatusType(replication_status.to_string()),
        version_purge_status: replication::VersionPurgeStatusType(purge_status.to_string()),
        ..Default::default()
    }
}

#[test]
fn a_purged_version_shows_its_purge_status() {
    let mut sent = HeaderMap::new();
    marker_headers(&mut sent, &deleted("", "COMPLETED", ""), false);
    assert_eq!(shown(&sent, xhttp::SRV_DELETE_REPLICATION_STATUS.get()), Some("COMPLETED"));
    assert!(!sent.contains_key(xhttp::SRV_DELETE_MARKER_REPLICATION_STATUS.get()), "no delete marker, so no marker status");
}

#[test]
fn a_delete_marker_shows_its_replication_status_and_marker_flags() {
    let mut sent = HeaderMap::new();
    marker_headers(&mut sent, &deleted("COMPLETED", "", "v-9"), false);
    assert_eq!(shown(&sent, xhttp::SRV_DELETE_MARKER_REPLICATION_STATUS.get()), Some("COMPLETED"));
    assert_eq!(shown(&sent, xhttp::AMZ_VERSION_ID), Some("v-9"));
    assert_eq!(shown(&sent, xhttp::AMZ_DELETE_MARKER), Some("true"));
    assert!(!sent.contains_key(xhttp::SRV_DELETE_REPLICATION_STATUS.get()), "the version was not purged");
}

#[test]
fn a_head_of_a_purged_delete_marker_shows_only_the_purge_status() {
    let mut sent = HeaderMap::new();
    marker_headers(&mut sent, &deleted("COMPLETED", "FAILED", "v-9"), true);
    assert_eq!(shown(&sent, xhttp::SRV_DELETE_REPLICATION_STATUS.get()), Some("FAILED"));
    assert!(!sent.contains_key(xhttp::SRV_DELETE_MARKER_REPLICATION_STATUS.get()), "HeadObject answers one replication status, and the purge status wins");
}

#[test]
fn a_head_of_a_delete_marker_with_no_purge_shows_the_marker_replication_status() {
    let mut headers = HeaderMap::new();

    marker_headers(&mut headers, &deleted("PENDING", "", "v-9"), true);

    assert_eq!(shown(&headers, xhttp::SRV_DELETE_MARKER_REPLICATION_STATUS.get()), Some("PENDING"));
    assert_eq!(shown(&headers, xhttp::AMZ_DELETE_MARKER), Some("true"));
    assert!(!headers.contains_key(xhttp::SRV_DELETE_REPLICATION_STATUS.get()));
}

#[test]
fn a_get_of_a_purged_delete_marker_shows_both_statuses() {
    let mut sent = HeaderMap::new();
    marker_headers(&mut sent, &deleted("COMPLETED", "FAILED", ""), false);
    assert_eq!(shown(&sent, xhttp::SRV_DELETE_REPLICATION_STATUS.get()), Some("FAILED"));
    assert_eq!(shown(&sent, xhttp::SRV_DELETE_MARKER_REPLICATION_STATUS.get()), Some("COMPLETED"));
    assert!(!sent.contains_key(xhttp::AMZ_VERSION_ID), "an entry without a version id answers no version id");
}

#[test]
fn a_delete_marker_without_a_replication_status_shows_only_the_marker_flags() {
    let mut sent = HeaderMap::new();
    marker_headers(&mut sent, &deleted("", "", "v-9"), false);
    assert_eq!(sent.iter().count(), 2);
    assert_eq!(shown(&sent, xhttp::AMZ_DELETE_MARKER), Some("true"));
}

#[test]
fn an_object_that_is_not_a_delete_marker_shows_no_marker_headers() {
    let stored = ObjectInfo {
        version_id: "v-9".to_string(),
        replication_status: replication::StatusType("COMPLETED".to_string()),
        version_purge_status: replication::VersionPurgeStatusType("COMPLETED".to_string()),
        ..Default::default()
    };
    let mut sent = HeaderMap::new();
    marker_headers(&mut sent, &stored, false);
    assert_eq!(shown(&sent, xhttp::SRV_DELETE_REPLICATION_STATUS.get()), Some("COMPLETED"), "a purged version of a live object still reports its purge status");
    assert!(!sent.contains_key(xhttp::SRV_DELETE_MARKER_REPLICATION_STATUS.get()) && !sent.contains_key(xhttp::AMZ_DELETE_MARKER), "the marker headers belong to a deleted version only");
}

fn request(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        xhttp::hdr::set(&mut headers, *name, *value);
    }
    headers
}

fn encrypted(entries: &[(&str, &str)]) -> ObjectInfo {
    let mut oi = ObjectInfo::default();
    for (name, value) in entries {
        oi.user_defined.insert((*name).to_string(), (*value).to_string());
    }
    oi
}

#[test]
fn a_kms_encrypted_object_answers_its_kms_key_and_context() {
    let oi = encrypted(&[
        (crypto::META_SEALED_KEY_KMS, "sealed"),
        (crypto::META_KEY_ID, "key-1"),
        (crypto::META_CONTEXT, "ctx-1"),
    ]);
    let mut sent = HeaderMap::new();
    sse_headers(&mut sent, &request(&[]), &oi);
    assert_eq!(shown(&sent, xhttp::AMZ_SERVER_SIDE_ENCRYPTION), Some(xhttp::AMZ_ENCRYPTION_KMS));
    assert_eq!(shown(&sent, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID), Some("arn:aws:kms:key-1"), "a bare key id is answered as the full ARN S3 shows");
    assert_eq!(shown(&sent, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT), Some("ctx-1"));
}

#[test]
fn a_kms_object_whose_client_sent_no_context_answers_no_context_header() {
    let oi = encrypted(&[(crypto::META_SEALED_KEY_KMS, "sealed"), (crypto::META_KEY_ID, "arn:aws:kms:eu-west-1:1:key/9")]);
    let mut sent = HeaderMap::new();
    sse_headers(&mut sent, &request(&[]), &oi);
    assert_eq!(shown(&sent, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID), Some("arn:aws:kms:eu-west-1:1:key/9"), "an id that is already an ARN is answered as it is");
    assert!(!sent.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT));
}

#[test]
fn an_sse_s3_object_answers_aes256() {
    let oi = encrypted(&[(crypto::META_SEALED_KEY_S3, "sealed")]);
    let mut sent = HeaderMap::new();
    sse_headers(&mut sent, &request(&[]), &oi);
    assert_eq!(shown(&sent, xhttp::AMZ_SERVER_SIDE_ENCRYPTION), Some(xhttp::AMZ_ENCRYPTION_AES));
    assert_eq!(sent.iter().count(), 1);
}

#[test]
fn an_sse_c_object_repeats_the_algorithm_and_key_digest_of_the_request() {
    let oi = encrypted(&[(crypto::META_SEALED_KEY_SSEC, "sealed")]);
    let asked = request(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, "Zm9v"),
    ]);
    let mut sent = HeaderMap::new();
    sse_headers(&mut sent, &asked, &oi);
    assert_eq!(shown(&sent, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM), Some("AES256"));
    assert_eq!(shown(&sent, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5), Some("Zm9v"));
    assert!(!sent.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION), "SSE-C never answers the plain SSE header");
}

#[test]
fn an_unencrypted_object_answers_no_sse_header() {
    let mut sent = HeaderMap::new();
    sse_headers(&mut sent, &request(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES)]), &ObjectInfo::default());
    assert!(sent.is_empty(), "the request may ask for encryption, but an object stored without it reports none");
}
