//! The headers of an object reply and the encoding of replies: what a client reads of an object, which metadata is kept
//! back, how non-ASCII metadata is encoded, and the namespace of the STS answers.
use s3lite_ctx::Ctx;
use anyhow::Result;
use s3lite_bucket_meta::bucket_metadata_sys::new_bucket_metadata_sys;
use s3lite_ilm::bucket_lifecycle::new_lifecycle_sys_over;
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_service_core::cmd::{
    AppState, HeaderEnv, add_stsxmlns, encode_response, encode_response_json, internal,
    must_get_request_id, needs_mime_encoding, set_common_headers, set_object_headers,
    set_parts_count_headers,
};
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, ObjectPartInfo, env};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_xl_storage::cmd::rename;
use std::borrow::Cow;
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
use s3lite_services::internal::http as xhttp;
use s3lite_time::Timestamp;
use serde::Serialize;
use std::sync::Arc;

/// A state without an object layer but with the systems the headers consult: the lifecycle of a bucket is not found.
fn app() -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(app)));
    app.ilm.set_lifecycle_sys(Arc::from(new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, app.host_ports())));
    app
}

fn header(headers: &::http::HeaderMap, name: &str) -> Option<String> {
    headers.get(name).map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
}

fn basic_object(size: i64) -> ObjectInfo {
    ObjectInfo { bucket: "bucket".into(), name: "key".into(), size, mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(), ..Default::default() }
}

async fn headers_of(object: ObjectInfo, range: Option<HTTPRangeSpec>, options: ObjectOptions) -> (Result<()>, ::http::HeaderMap) {
    let app = app();
    let ctx = Ctx::background();
    let env = HeaderEnv { app, ctx: &ctx };
    let mut headers = ::http::HeaderMap::new();
    let outcome = set_object_headers(&env, &mut headers, object, range, options).await;
    (outcome, headers)
}

#[test]
fn a_request_id_is_the_time_in_upper_case_hex() {
    let moment = Timestamp::from_unix(1, 0).unwrap();
    assert_eq!(must_get_request_id(moment), format!("{:X}", 1_000_000_000_i64));
}

#[test]
fn common_headers_name_the_server_and_the_region_only_when_there_is_one() {
    let mut headers = ::http::HeaderMap::new();
    set_common_headers(&mut headers, "");
    assert!(header(&headers, "server").is_some());
    assert_eq!(header(&headers, "accept-ranges").as_deref(), Some("bytes"));
    assert!(header(&headers, "x-amz-bucket-region").is_none());

    let mut headers = ::http::HeaderMap::new();
    headers.insert("x-amz-server-side-encryption-customer-key", "secret".parse().unwrap());
    set_common_headers(&mut headers, "eu-west-1");
    assert_eq!(header(&headers, "x-amz-bucket-region").as_deref(), Some("eu-west-1"));
    assert!(header(&headers, "x-amz-server-side-encryption-customer-key").is_none(), "sensitive headers are removed");
}

#[derive(Serialize)]
#[serde(rename = "Thing")]
struct Thing {
    #[serde(rename = "Name")]
    name: String,
}

#[derive(Serialize)]
#[serde(rename = "AssumeRoleResponse")]
struct StsAnswer {
    #[serde(rename = "Id")]
    id: String,
}

struct Unwritable;

impl Serialize for Unwritable {
    fn serialize<Out: serde::Serializer>(&self, _out: Out) -> std::result::Result<Out::Ok, Out::Error> {
        Err(serde::ser::Error::custom("cannot be written"))
    }
}

#[test]
fn a_reply_is_written_as_xml_with_the_sts_namespace_on_sts_answers() {
    let plain = String::from_utf8(encode_response(&Thing { name: "n".into() })).unwrap();
    assert!(plain.starts_with("<?xml"), "{plain}");
    assert!(plain.contains("<Thing>") && !plain.contains("sts.amazonaws.com"), "{plain}");

    let sts = String::from_utf8(encode_response(&StsAnswer { id: "i".into() })).unwrap();
    assert!(sts.contains("<AssumeRoleResponse xmlns=\"https://sts.amazonaws.com/doc/2011-06-15/\">"), "{sts}");

    assert!(encode_response(&Unwritable).is_empty(), "a reply that cannot be written is empty");
}

#[test]
fn the_sts_namespace_is_added_once_and_only_to_the_sts_roots() {
    use std::borrow::Cow;
    let namespaced = "<AssumeRoleResponse xmlns=\"x\"><a/></AssumeRoleResponse>";
    assert!(matches!(add_stsxmlns(namespaced), Cow::Borrowed(_)));
    assert!(matches!(add_stsxmlns("<Other><a/></Other>"), Cow::Borrowed(_)));
    assert!(matches!(add_stsxmlns("not xml"), Cow::Borrowed(_)));
    assert_eq!(add_stsxmlns("<ErrorResponse><a/></ErrorResponse>"), "<ErrorResponse xmlns=\"https://sts.amazonaws.com/doc/2011-06-15/\"><a/></ErrorResponse>");
    assert_eq!(add_stsxmlns("<AssumeRoleResponse/>"), "<AssumeRoleResponse xmlns=\"https://sts.amazonaws.com/doc/2011-06-15/\"/>");
}

#[test]
fn json_replies_end_with_a_newline_and_unwritable_values_leave_only_the_newline() {
    assert_eq!(encode_response_json(&serde_json::json!({"a": 1})), b"{\"a\":1}\n");
    assert_eq!(encode_response_json(&Unwritable), b"\n");
}

#[test]
fn a_multipart_object_reports_its_parts_count() {
    let mut headers = ::http::HeaderMap::new();
    let mut object = basic_object(10);
    object.e_tag = "abc-2".into();
    object.parts = vec![ObjectPartInfo { number: 1, size: 5, actual_size: 5, ..Default::default() }, ObjectPartInfo { number: 2, size: 5, actual_size: 5, ..Default::default() }];
    set_parts_count_headers(&mut headers, &object);
    assert_eq!(header(&headers, "x-amz-mp-parts-count").as_deref(), Some("2"));

    let mut headers = ::http::HeaderMap::new();
    object.e_tag = "abc".into();
    set_parts_count_headers(&mut headers, &object);
    assert!(headers.is_empty(), "a single part upload has no parts count");
    object.e_tag = "abc-2".into();
    object.parts.clear();
    set_parts_count_headers(&mut headers, &object);
    assert!(headers.is_empty());
}

#[tokio::test]
async fn the_entity_headers_describe_the_object() {
    let mut object = basic_object(7);
    object.e_tag = "etag1".into();
    object.content_type = "text/plain".into();
    object.content_encoding = "gzip".into();
    object.expires = Timestamp::from_unix(1_800_000_000, 0).unwrap();
    let (outcome, headers) = headers_of(object, None, ObjectOptions::default()).await;
    outcome.unwrap();
    assert_eq!(header(&headers, "etag").as_deref(), Some("\"etag1\""));
    assert_eq!(header(&headers, "content-type").as_deref(), Some("text/plain"));
    assert_eq!(header(&headers, "content-encoding").as_deref(), Some("gzip"));
    assert_eq!(header(&headers, "content-length").as_deref(), Some("7"));
    assert!(header(&headers, "last-modified").unwrap().ends_with("GMT"));
    assert!(header(&headers, "expires").is_some());
    assert!(header(&headers, "content-range").is_none());
}

#[tokio::test]
async fn an_object_without_entity_properties_has_only_the_modification_time_and_the_length() {
    let (outcome, headers) = headers_of(basic_object(3), None, ObjectOptions::default()).await;
    outcome.unwrap();
    for absent in ["etag", "content-type", "content-encoding", "expires"] {
        assert!(header(&headers, absent).is_none(), "{absent}");
    }
    assert_eq!(header(&headers, "content-length").as_deref(), Some("3"));
}

#[tokio::test]
async fn a_range_gets_its_length_and_content_range_and_a_wrong_range_is_an_error() {
    let range = HTTPRangeSpec { is_suffix_length: false, start: 2, end: 5 };
    let (outcome, headers) = headers_of(basic_object(10), Some(range), ObjectOptions::default()).await;
    outcome.unwrap();
    assert_eq!(header(&headers, "content-length").as_deref(), Some("4"));
    assert_eq!(header(&headers, "content-range").as_deref(), Some("bytes 2-5/10"));

    let beyond = HTTPRangeSpec { is_suffix_length: false, start: 50, end: 60 };
    let (outcome, _) = headers_of(basic_object(10), Some(beyond), ObjectOptions::default()).await;
    assert!(outcome.is_err());
}

#[tokio::test]
async fn a_part_number_selects_the_range_of_that_part() {
    let mut object = basic_object(10);
    object.parts = vec![ObjectPartInfo { number: 1, size: 4, actual_size: 4, ..Default::default() }, ObjectPartInfo { number: 2, size: 6, actual_size: 6, ..Default::default() }];
    let options = ObjectOptions { part_number: 2, ..Default::default() };
    let (outcome, headers) = headers_of(object.clone(), None, options).await;
    outcome.unwrap();
    assert_eq!(header(&headers, "content-length").as_deref(), Some("6"));
    assert_eq!(header(&headers, "content-range").as_deref(), Some("bytes 4-9/10"));

    // the existence of the part is the caller's check: a number past the last part selects the range of the last one
    let past_the_end = ObjectOptions { part_number: 3, ..Default::default() };
    let (outcome, headers) = headers_of(object, None, past_the_end).await;
    outcome.unwrap();
    assert_eq!(header(&headers, "content-range").as_deref(), Some("bytes 4-9/10"));
}

#[tokio::test]
async fn tags_are_reported_as_a_count_and_on_demand_as_values() {
    let mut object = basic_object(1);
    object.user_tags = "a=1&b=2".into();

    let counted = ObjectOptions { tagging_count: true, ..Default::default() };
    let (_, headers) = headers_of(object.clone(), None, counted).await;
    assert_eq!(header(&headers, "x-amz-tagging-count").as_deref(), Some("2"));
    assert!(header(&headers, "x-amz-tagging").is_none());

    let with_values = ObjectOptions { tagging_count: true, tagging: true, ..Default::default() };
    let (_, headers) = headers_of(object.clone(), None, with_values).await;
    assert_eq!(header(&headers, "x-amz-tagging").as_deref(), Some("a=1&b=2"));

    let (_, headers) = headers_of(object.clone(), None, ObjectOptions::default()).await;
    assert!(header(&headers, "x-amz-tagging-count").is_none(), "the caller may not read tags");

    object.user_tags = "%%%".into();
    let counted = ObjectOptions { tagging_count: true, ..Default::default() };
    let (_, headers) = headers_of(object, None, counted).await;
    assert!(header(&headers, "x-amz-tagging-count").is_none(), "tags that do not parse are not reported");
}

#[tokio::test]
async fn user_defined_metadata_is_sent_except_what_is_internal_or_empty() {
    let mut object = basic_object(1);
    let internal = format!("{}something", RESERVED_METADATA_PREFIX);
    for (key, value) in [
        ("x-amz-object-lock-mode", ""),
        ("x-amz-object-lock-retain-until-date", ""),
        ("x-amz-meta-plain", "value"),
        ("x-amz-meta-umlaut", "caf\u{e9}"),
        ("x-amz-meta-punctuation", "caf\u{e9}, ok"),
        ("Content-Language", "en"),
        ("x-amz-tagging", "a=b"),
        ("x-amz-tagging-count", "1"),
        ("x-amz-server-side-encryption-aws-kms-key-id", "key"),
        (internal.as_str(), "hidden"),
    ] {
        object.user_defined.insert(key.to_string(), value.to_string());
    }
    object.user_defined.insert("X-Amz-Object-Lock-Mode".to_string(), "GOVERNANCE".to_string());
    let (outcome, headers) = headers_of(object, None, ObjectOptions::default()).await;
    outcome.unwrap();
    assert!(header(&headers, "x-amz-object-lock-retain-until-date").is_none());
    assert_eq!(header(&headers, "x-amz-object-lock-mode").as_deref(), Some("GOVERNANCE"));
    assert_eq!(header(&headers, "x-amz-meta-plain").as_deref(), Some("value"));
    assert_eq!(header(&headers, "x-amz-meta-umlaut").as_deref(), Some("=?UTF-8?q?caf=C3=A9?="));
    assert_eq!(header(&headers, "x-amz-meta-punctuation").as_deref(), Some("=?UTF-8?b?Y2Fmw6ksIG9r?="));
    assert_eq!(header(&headers, "content-language").as_deref(), Some("en"));
    assert!(header(&headers, "x-amz-tagging").is_none() && header(&headers, "x-amz-tagging-count").is_none());
    assert!(headers.keys().all(|name| !name.as_str().contains("internal")), "internal metadata stays on the server");
}

#[tokio::test]
async fn the_state_of_the_object_is_reported() {
    let mut object = basic_object(1);
    object.actual_size = Some(1);
    object.version_id = "3f5d0c4a-0000-4000-8000-000000000001".into();
    object.replication_status = s3lite_services::internal::bucket::replication::StatusType("COMPLETED".to_string());
    object.user_defined.insert(format!("{}compression", RESERVED_METADATA_PREFIX), "klauspost/compress/s2".into());
    let (outcome, headers) = headers_of(object, None, ObjectOptions::default()).await;
    outcome.unwrap();
    assert_eq!(header(&headers, "x-amz-version-id").as_deref(), Some("3f5d0c4a-0000-4000-8000-000000000001"));
    assert_eq!(header(&headers, "x-amz-replication-status").as_deref(), Some("COMPLETED"));
    assert_eq!(header(&headers, xhttp::SRV_COMPRESSED).as_deref(), Some("s2"));

    let mut object = basic_object(1);
    object.version_id = NULL_VERSION_ID.into();
    let (_, headers) = headers_of(object, None, ObjectOptions::default()).await;
    assert!(header(&headers, "x-amz-version-id").is_none(), "the null version has no version header");
    assert!(header(&headers, "x-amz-replication-status").is_none());
}

#[tokio::test]
async fn a_transitioned_object_reports_the_storage_class_of_its_tier() {
    let mut object = basic_object(1);
    object.transitioned_object.status = "complete".into();
    object.transitioned_object.tier = "WARM".into();
    let (outcome, headers) = headers_of(object, None, ObjectOptions::default()).await;
    outcome.unwrap();
    assert_eq!(header(&headers, "x-amz-storage-class").as_deref(), Some("WARM"));
}

#[tokio::test]
async fn object_metadata_needs_mime_encoding_only_outside_printable_ascii() {
    assert!(!needs_mime_encoding("plain text\twith tab"));
    assert!(needs_mime_encoding("caf\u{e9}"));
    assert!(needs_mime_encoding("line\nbreak"));
    assert!(needs_mime_encoding("\u{7f}"));
}
