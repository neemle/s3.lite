//! The IAM administration APIs of service accounts, access keys, policies, import and export as native handlers
//! (`admin_handlers_users` parts 07-12): the routes answer by method and query, a server without object layer answers in the
//! JSON error format of administration, and the helpers of the handlers (zip, JSON encoding, expiration, policy names).
use axum::body::Body;
use s3lite_api::cmd::rest_kit::ZipBuf;
use s3lite_api::cmd::*;
use s3lite_time::Timestamp;
use tower::ServiceExt;

/// Every route ported to a native handler, as `(method, uri)` with the query its patterns need.
const ROUTES: [(&str, &str); 15] = [
    ("GET", "/minio/admin/v3/accountinfo"),
    ("GET", "/minio/admin/v3/info-access-key?accessKey=AKIA"),
    ("GET", "/minio/admin/v3/info-canned-policy?name=readonly"),
    ("GET", "/minio/admin/v3/list-canned-policies?bucket=photos"),
    ("GET", "/minio/admin/v3/list-canned-policies"),
    ("GET", "/minio/admin/v3/idp/builtin/policy-entities?user=alice"),
    ("DELETE", "/minio/admin/v3/remove-canned-policy?name=readonly"),
    ("PUT", "/minio/admin/v3/add-canned-policy?name=readonly"),
    ("PUT", "/minio/admin/v3/set-user-or-group-policy?policyName=readonly&userOrGroup=alice&isGroup=false"),
    ("POST", "/minio/admin/v3/idp/builtin/policy/attach"),
    ("GET", "/minio/admin/v3/export-iam"),
    ("PUT", "/minio/admin/v3/import-iam"),
    ("PUT", "/minio/admin/v3/import-iam-v2"),
    ("POST", "/minio/admin/v3/revoke-tokens/ldap"),
    ("PUT", "/minio/admin/v3/idp/ldap/add-service-account"),
];

async fn call(method: &str, uri: &str) -> http::Response<Body> {
    let req = http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
    adminRoutes(app(), true).oneshot(req).await.unwrap()
}

async fn status(method: &str, uri: &str) -> u16 {
    call(method, uri).await.status().as_u16()
}

#[tokio::test(flavor = "multi_thread")]
async fn ported_routes_are_reachable() {
    for (method, uri) in ROUTES {
        let status = status(method, uri).await;
        assert!(status != 404 && status != 405, "{method} {uri}: {status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_method_gives_405() {
    // no route of these paths serves PATCH
    for (_, uri) in ROUTES {
        assert_eq!(status("PATCH", uri).await, 405, "PATCH {uri}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_required_query_gives_404() {
    for uri in [
        "/minio/admin/v3/info-access-key",
        "/minio/admin/v3/info-canned-policy",
        "/minio/admin/v3/add-canned-policy",
    ] {
        let method = if uri.contains("add-") { "PUT" } else { "GET" };
        assert_eq!(status(method, uri).await, 404, "{method} {uri}");
    }
    assert_eq!(status("DELETE", "/minio/admin/v3/remove-canned-policy").await, 404);
    // the set-policy route needs all of its three queries, and `isGroup` a boolean
    for uri in [
        "/minio/admin/v3/set-user-or-group-policy",
        "/minio/admin/v3/set-user-or-group-policy?policyName=p&userOrGroup=u",
        "/minio/admin/v3/set-user-or-group-policy?policyName=p&userOrGroup=u&isGroup=maybe",
    ] {
        assert_eq!(status("PUT", uri).await, 404, "{uri}");
    }
}

/// Without an object layer every handler answers ServerNotInitialized in the JSON error format.
#[tokio::test(flavor = "multi_thread")]
async fn without_object_layer_the_answer_is_a_json_error() {
    for (method, uri) in ROUTES {
        let resp = call(method, uri).await;
        assert_eq!(resp.status().as_u16(), 503, "{method} {uri}");
        assert_eq!(resp.headers().get("content-type").map(|v| v.to_str().unwrap()), Some("application/json"), "{method} {uri}");
        assert!(resp.headers().contains_key("x-amz-request-id"), "{method} {uri}: standard headers");
        let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("XMinioServerNotInitialized"), "{method} {uri}: {text}");
    }
}

#[test]
fn json_line_ends_with_a_newline() {
    let line = jsonLine(&serde_json::json!({"a": [1, 2]})).unwrap();
    assert_eq!(line, b"{\"a\":[1,2]}\n");
}

#[test]
fn mapped_policy_names_split_at_commas() {
    assert_eq!(mappedPolicyNames("readonly,writeonly"), ["readonly", "writeonly"]);
    assert_eq!(mappedPolicyNames("one"), ["one"]);
}

#[test]
fn expiration_adds_the_remaining_seconds_to_the_condition_values() {
    let mut values = std::collections::HashMap::new();
    // no expiration, the zero time and the sentinel add nothing
    addExpirationToCondValues(&None, &mut values).unwrap();
    addExpirationToCondValues(&Some(Timestamp::zero()), &mut values).unwrap();
    assert!(values.is_empty());
    // a time in the past is refused
    let past = Timestamp::from_unix(Timestamp::now().unix() - 60, 0).unwrap();
    assert!(addExpirationToCondValues(&Some(past), &mut values).is_err());
    // a time in the future gives the seconds that are left
    let future = Timestamp::from_unix(Timestamp::now().unix() + 3600, 0).unwrap();
    addExpirationToCondValues(&Some(future), &mut values).unwrap();
    let secs: i64 = values["DurationSeconds"][0].parse().unwrap();
    assert!((3590..=3600).contains(&secs), "{secs}");
}

#[test]
fn iam_export_names_every_document() {
    assert_eq!(iamExportFiles.len(), 7);
    assert!(iamExportFiles.contains(&allSvcAcctsFile));
    assert_eq!(format!("{iamAssetsDir}/{allPoliciesFile}"), "iam-assets/policies.json");
}

#[test]
fn zip_buffer_gives_an_archive_the_import_reads_back() {
    let mut zip = ZipBuf::new();
    for file in iamExportFiles.iter() {
        zip.add(&format!("{iamAssetsDir}/{file}"), 0o600, Timestamp::now(), format!("{{\"file\":\"{file}\"}}").as_bytes()).unwrap();
    }
    let mut zin = ZipIn::new(zip.finish().unwrap()).unwrap();
    assert_eq!(zin.names().len(), 7);
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zin.open("iam-assets/users.json").unwrap(), &mut text).unwrap();
    assert_eq!(text, "{\"file\":\"users.json\"}");
    // a file that is not in the archive is not found (the import skips it)
    assert!(zin.open("iam-assets/nothing.json").is_err());
}
