//! The policy condition values of a request given as plain data (`ReqHead`): what a policy condition can read of the
//! request, the credentials and the tags, and what a client cannot make it read.
use http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use s3lite_bucket_meta::bucket_policy::get_sts_condition_values;
use s3lite_iam::AuthPorts;
use s3lite_notify::internal::event::target;
use s3lite_request_auth::req_head;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AppState, BucketMetadataStore, TagCtx};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::condition_values::{
    get_condition_values, get_condition_values_with_existing_tags, get_condition_values_with_tags,
};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::auth;
use std::collections::HashMap;

type Values = HashMap<String, Vec<String>>;

fn head(method: &str, target: &str, headers: &[(&str, &str)], secure: bool) -> ReqHead {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    ReqHead::new(&Method::from_bytes(method.as_bytes()).unwrap(), &target.parse::<Uri>().unwrap(), &map, "10.1.2.3:4567", secure)
}

fn state() -> &'static AppState {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    *state.iam.active_cred.write() = auth::Credentials { access_key: "root".to_string(), secret_key: "rootsecret".to_string(), ..Default::default() };
    state
}

fn values(head: &ReqHead, cred: &auth::Credentials) -> Values {
    get_condition_values(&state().iam, head, "", cred)
}

fn one<'a>(test_values: &'a Values, key: &str) -> Option<&'a str> {
    test_values.get(key).and_then(|values| values.first()).map(String::as_str)
}

fn user(name: &str) -> auth::Credentials {
    auth::Credentials { access_key: name.to_string(), secret_key: "secret".to_string(), ..Default::default() }
}

#[test]
fn transport_and_caller_values() {
    let anon = values(&head("GET", "/b/k", &[("host", "h"), ("user-agent", "ua/1"), ("referer", "http://r/")], true), &auth::anonymous_credentials());
    assert_eq!(one(&anon, "SecureTransport"), Some("true"));
    assert_eq!((one(&anon, "SourceIp"), one(&anon, "UserAgent"), one(&anon, "Referer")), (Some("10.1.2.3"), Some("ua/1"), Some("http://r/")));
    assert_eq!(one(&anon, "principaltype"), Some("Anonymous"));
    let plain = values(&head("GET", "/b/k", &[("host", "h")], false), &user("alice"));
    assert_eq!((one(&plain, "SecureTransport"), one(&plain, "principaltype"), one(&plain, "username")), (Some("false"), Some("User"), Some("alice")));
    assert_eq!(one(&values(&head("GET", "/", &[], false), &user("root")), "principaltype"), Some("Account"));
}

#[test]
fn principal_of_a_service_account_is_its_parent() {
    let mut credentials = user("svckey");
    credentials.parent_user = "parent".to_string();
    credentials.claims.insert("sa-policy".to_string(), serde_json::json!("inherited"));
    credentials.claims.insert("sub".to_string(), serde_json::json!("subject"));
    let test_values = values(&head("GET", "/", &[], false), &credentials);
    assert_eq!((one(&test_values, "username"), one(&test_values, "userid"), one(&test_values, "principaltype")), (Some("parent"), Some("parent"), Some("AssumedRole")));
    assert_eq!(one(&test_values, "sub"), Some("subject"));
}

#[test]
fn signature_values_follow_the_kind_of_authentication() {
    let signed = head("PUT", "/b/k", &[("authorization", "AWS4-HMAC-SHA256 Credential=a/b"), ("x-amz-content-sha256", "UNSIGNED-PAYLOAD")], false);
    let test_values = values(&signed, &user("a"));
    assert_eq!((one(&test_values, "signatureversion"), one(&test_values, "authType")), (Some("AWS4-HMAC-SHA256"), Some("REST-HEADER")));
    assert_eq!(one(&test_values, "X-Amz-Content-Sha256"), Some("UNSIGNED-PAYLOAD"));
    let v2 = values(&head("GET", "/b/k", &[("authorization", "AWS a:sig")], false), &user("a"));
    assert_eq!((one(&v2, "signatureversion"), one(&v2, "authType")), (Some("AWS"), Some("REST-HEADER")));
    let presigned = head("GET", "/b/k?X-Amz-Credential=a%2Fb&X-Amz-Date=20300101T000000Z&X-Amz-Content-Sha256=abc", &[], false);
    let test_values = values(&presigned, &user("a"));
    assert_eq!((one(&test_values, "signatureversion"), one(&test_values, "authType")), (Some("AWS4-HMAC-SHA256"), Some("REST-QUERY-STRING")));
    assert!(one(&test_values, "signatureAge").is_some());
    let anonymous = values(&head("GET", "/b/k", &[], false), &auth::anonymous_credentials());
    assert_eq!((one(&anonymous, "signatureversion"), one(&anonymous, "authType")), (Some(""), Some("")));
}

#[test]
fn unsigned_trailer_is_sigv4_only_with_an_authorization_header() {
    let target = [("x-amz-content-sha256", "STREAMING-UNSIGNED-PAYLOAD-TRAILER")];
    let anonymous = values(&head("PUT", "/b/k", &target, false), &auth::anonymous_credentials());
    assert_eq!(one(&anonymous, "signatureversion"), Some(""));
    let signed = [target[0], ("authorization", "AWS4-HMAC-SHA256 Credential=a/b")];
    assert_eq!(one(&values(&head("PUT", "/b/k", &signed, false), &user("a")), "signatureversion"), Some("AWS4-HMAC-SHA256"));
}

#[test]
fn version_comes_trimmed_from_the_query_or_the_copy_source() {
    let queried = values(&head("GET", "/b/k?versionId=%20v1%20", &[], false), &user("a"));
    assert_eq!(one(&queried, "versionid"), Some("v1"));
    let copy = values(&head("PUT", "/b/k", &[("x-amz-copy-source", "/src/key?versionId=v2")], false), &user("a"));
    assert_eq!(one(&copy, "versionid"), Some("v2"));
    assert!(values(&head("GET", "/b/k", &[], false), &user("a")).get("versionid").is_none());
}

#[test]
fn listing_parameters_are_query_values_only() {
    let test_values = values(&head("GET", "/b?prefix=p%2F&delimiter=%2F&max-keys=5", &[("prefix", "evil"), ("delimiter", "evil")], false), &user("a"));
    assert_eq!((one(&test_values, "prefix"), one(&test_values, "delimiter"), one(&test_values, "max-keys")), (Some("p/"), Some("/"), Some("5")));
    let only_header = values(&head("GET", "/b", &[("prefix", "evil")], false), &user("a"));
    assert!(only_header.get("prefix").is_none() && only_header.get("Prefix").is_none());
}

#[test]
fn storage_class_comes_from_the_header_or_the_query() {
    let header = values(&head("PUT", "/b/k", &[("x-amz-storage-class", "REDUCED_REDUNDANCY")], false), &user("a"));
    assert_eq!(one(&header, "x-amz-storage-class"), Some("REDUCED_REDUNDANCY"));
    let query = values(&head("PUT", "/b/k?x-amz-storage-class=STANDARD_IA", &[], false), &user("a"));
    assert_eq!(one(&query, "x-amz-storage-class"), Some("STANDARD_IA"));
}

#[test]
fn tags_and_object_lock_values() {
    let req_head = head("PUT", "/b/k", &[("x-amz-tagging", "a=1&b=2"), ("x-amz-object-lock-mode", "GOVERNANCE")], false);
    let with_existing_tags = get_condition_values_with_existing_tags(&state().iam, &req_head, "", &user("a"), "old=x");
    assert_eq!((one(&with_existing_tags, "RequestObjectTag/a"), one(&with_existing_tags, "RequestObjectTag/b"), one(&with_existing_tags, "ExistingObjectTag/old")), (Some("1"), Some("2"), Some("x")));
    let mut keys = with_existing_tags["RequestObjectTagKeys"].clone();
    keys.sort();
    assert_eq!(keys, ["a", "b"]);
    assert_eq!(one(&with_existing_tags, "Object-Lock-Mode"), Some("GOVERNANCE"));
    assert!(with_existing_tags.get("X-Amz-Tagging").is_none(), "the tag header is not offered as a client value");
    let requested = get_condition_values_with_tags(&state().iam, &req_head, "eu", &user("a"), TagCtx { existing: "", request: Some("c=3") });
    assert_eq!((one(&requested, "RequestObjectTag/c"), one(&requested, "LocationConstraint")), (Some("3"), Some("eu")));
    assert!(requested.get("RequestObjectTag/a").is_none(), "the tags of the call replace the header");
}

#[test]
fn groups_come_from_the_claim_else_from_the_credentials() {
    let mut credentials = user("a");
    credentials.groups = vec!["g1".to_string()];
    assert_eq!(values(&head("GET", "/", &[], false), &credentials)["groups"], ["g1"]);
    credentials.claims.insert("groups".to_string(), serde_json::json!(["c1", "c2"]));
    assert_eq!(values(&head("GET", "/", &[], false), &credentials)["groups"], ["c1", "c2"]);
}

#[test]
fn sts_values_carry_the_duration() {
    let mut form = s3lite_urlkit::Values::new();
    form.set("DurationSeconds", "900");
    assert_eq!(get_sts_condition_values(&form, "", &user("a"))["DurationSeconds"], ["900"]);
}
