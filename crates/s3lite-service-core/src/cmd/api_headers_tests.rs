//! The reply headers of an object call: what the server says about itself, about the entity, the tags, the user
//! metadata, the range of the body and the state of the object.
use super::*;
use crate::internal::bucket::lifecycle;
use crate::internal::http as xhttp;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_ctx::Ctx;
use s3lite_host_ports::impl_hub_any;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

/// A process state of its own for one test: the headers read the site region, the lifecycle slot and the storage-class
/// switch out of it, so every test installs its own and none of them waits on another.
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// The request the headers are written for: this process state and a context with no client deadline. The lifecycle slot of
/// the state is filled with a system that refuses every bucket, because the headers read it for every object.
fn env(state: &'static AppState) -> HeaderEnv<'static> {
    state.ilm.lifecycle_sys.svc_set(Some(Arc::new(RefusingLifecycle) as Arc<dyn LifecycleSysHandle>));
    HeaderEnv { app: state, ctx: Box::leak(Box::new(Ctx::background())) }
}

fn object(size: i64) -> ObjectInfo {
    ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), size, ..Default::default() }
}

fn options() -> ObjectOptions {
    ObjectOptions::default()
}

/// A GET or HEAD that is allowed to learn how many tags the object carries.
fn counting_options() -> ObjectOptions {
    let mut opts = ObjectOptions::default();
    opts.tagging_count = true;
    opts
}

/// A lifecycle system that refuses every bucket.
struct RefusingLifecycle;

impl_hub_any!(RefusingLifecycle);

#[async_trait::async_trait]
impl LifecycleSysHandle for RefusingLifecycle {
    async fn get_value(&self, bucket_name: &str) -> anyhow::Result<lifecycle::Lifecycle> {
        anyhow::bail!("no lifecycle system for bucket {bucket_name}")
    }

    fn trace(&self, _object: ObjectInfo) -> LifecycleTrace {
        Box::new(|_action, _tags, _error| {})
    }
}

/// The lifecycle system of these tests: it answers one bucket with one document and refuses every other bucket.
struct OneLifecycle {
    bucket: String,
    document: lifecycle::Lifecycle,
}

impl_hub_any!(OneLifecycle);

#[async_trait::async_trait]
impl LifecycleSysHandle for OneLifecycle {
    async fn get_value(&self, bucket_name: &str) -> anyhow::Result<lifecycle::Lifecycle> {
        if bucket_name == self.bucket {
            Ok(self.document.clone())
        } else {
            anyhow::bail!("no lifecycle system for bucket {bucket_name}")
        }
    }

    fn trace(&self, _object: ObjectInfo) -> LifecycleTrace {
        Box::new(|_action, _tags, _error| {})
    }
}

#[test]
fn the_id_of_a_request_is_the_time_it_arrived_in_hexadecimal() {
    assert_eq!(must_get_request_id(Timestamp::from_secs_nanos(1, 0)), format!("{:X}", 1_000_000_000_i64));
    assert_eq!(must_get_request_id(Timestamp::zero()), "0");
}

#[test]
fn the_common_headers_name_the_server_and_the_ranges_and_hide_the_customer_material() {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::HeaderName::from_static("x-amz-server-side-encryption-customer-key"), "a-key".parse().unwrap());
    headers.insert(::http::HeaderName::from_static("x-amz-meta-x-amz-unencrypted-content-length"), "10".parse().unwrap());
    set_common_headers(&mut headers, "");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::SERVER_INFO), SRV_STORE_NAME);
    assert_eq!(xhttp::hdr::get(&headers, xhttp::ACCEPT_RANGES), "bytes");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_BUCKET_REGION), "", "a server without a region names none");
    assert!(headers.get("x-amz-server-side-encryption-customer-key").is_none(), "the customer key of the request never goes back");
    assert!(headers.get("x-amz-meta-x-amz-unencrypted-content-length").is_none(), "nor does the length behind the encryption");

    let mut with_region = ::http::HeaderMap::new();
    set_common_headers(&mut with_region, "eu-west-1");
    assert_eq!(xhttp::hdr::get(&with_region, xhttp::AMZ_BUCKET_REGION), "eu-west-1");
}

#[test]
fn a_response_is_encoded_as_json_and_ends_with_a_newline() {
    let body = encode_response_json(&serde_json::json!({ "Name": "bucket" }));
    assert_eq!(String::from_utf8(body).unwrap(), "{\"Name\":\"bucket\"}\n");
}

#[test]
fn the_number_of_parts_is_only_sent_for_an_object_whose_etag_counts_them() {
    let mut multipart = object(100);
    multipart.e_tag = "1-2".to_string();
    multipart.parts = vec![ObjectPartInfo::default(), ObjectPartInfo::default()];
    let mut headers = ::http::HeaderMap::new();
    set_parts_count_headers(&mut headers, &multipart);
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_MP_PARTS_COUNT), "2");

    for (etag, parts) in [("single", 2usize), ("1-2", 0), ("", 0)] {
        let mut plain = object(100);
        plain.e_tag = etag.to_string();
        plain.parts = vec![ObjectPartInfo::default(); parts];
        let mut headers = ::http::HeaderMap::new();
        set_parts_count_headers(&mut headers, &plain);
        assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_MP_PARTS_COUNT), "", "{etag} with {parts} parts sends no count");
    }
}

#[test]
fn a_value_needs_mime_encoding_only_when_it_holds_a_byte_outside_the_printable_ascii() {
    assert!(!needs_mime_encoding("plain text"), "a space and a tab travel as they are");
    assert!(!needs_mime_encoding("~"), "the last printable character travels");
    assert!(needs_mime_encoding("\u{e9}"), "a non-ASCII character does not");
    assert!(needs_mime_encoding("a\u{0}b"), "nor does a control character");
}

#[tokio::test]
async fn the_user_metadata_of_an_object_becomes_reply_headers_and_the_hidden_entries_stay_out() {
    let state = app();
    let env = env(state);
    let mut obj = object(10);
    obj.user_defined = HashMap::from([
        (xhttp::AMZ_OBJECT_LOCK_MODE.to_string(), "GOVERNANCE".to_string()),
        (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_string(), String::new()),
        ("x-older-internal-inline-data".to_string(), "1".to_string()),
        (xhttp::AMZ_TAG_COUNT.to_string(), "2".to_string()),
        (xhttp::AMZ_OBJECT_TAGGING.to_string(), "a=b".to_string()),
        (xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH.to_string(), "10".to_string()),
        (xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5.to_string(), "xyz".to_string()),
        ("Cache-Control".to_string(), "no-cache".to_string()),
        ("X-Amz-Meta-Key".to_string(), "value".to_string()),
        ("X-Amz-Meta-Empty".to_string(), String::new()),
        ("X-Amz-Meta-Accent".to_string(), "\u{e9}".to_string()),
        ("X-Amz-Meta-Quote".to_string(), "a\"b".to_string()),
        ("X-S3lite-Meta-AccentQuote".to_string(), "\u{e9}\"".to_string()),
    ]);
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj, None, options()).await.unwrap();

    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_OBJECT_LOCK_MODE), "GOVERNANCE", "an object-lock entry that has a value is sent under its own name");
    for name in [xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "x-older-internal-inline-data", xhttp::AMZ_TAG_COUNT, xhttp::AMZ_OBJECT_TAGGING, xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5] {
        assert_eq!(xhttp::hdr::get(&headers, name), "", "{name} never reaches the client");
    }
    assert_eq!(xhttp::hdr::get(&headers, "Cache-Control"), "no-cache", "an entry that is no user metadata keeps its name and its value");
    assert_eq!(xhttp::hdr::get(&headers, "x-amz-meta-key"), "value", "user metadata is lower-cased and travels as it is when nothing has to be encoded");
    assert_eq!(headers.get("x-amz-meta-empty").unwrap().as_bytes(), b"");
    assert_eq!(xhttp::hdr::get(&headers, "x-amz-meta-accent"), "=?UTF-8?q?=C3=A9?=", "a value that is mostly ASCII takes the Q encoding");
    assert_eq!(xhttp::hdr::get(&headers, "x-amz-meta-quote"), "a\"b", "a quote alone needs no encoding: the value is printable ASCII");
    assert_eq!(xhttp::hdr::get(&headers, "x-s3lite-meta-accentquote"), "=?UTF-8?b?w6ki?=", "a value that has to be encoded and holds a character the Q encoding cannot carry takes the B encoding");
}

#[tokio::test]
async fn the_headers_of_an_object_describe_the_entity_and_the_tags_a_call_may_read() {
    let state = app();
    let env = env(state);
    let mut obj = object(100);
    obj.mod_time = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    obj.e_tag = "etag".to_string();
    obj.content_type = "text/plain".to_string();
    obj.content_encoding = "gzip".to_string();
    obj.expires = Timestamp::from_unix(1_800_000_000, 0).unwrap();
    obj.user_tags = "a=b&c=d".to_string();
    let mut opts = options();
    opts.tagging_count = true;
    opts.tagging = true;

    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj.clone(), None, opts).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::LAST_MODIFIED), obj.mod_time.to_http_date());
    assert_eq!(xhttp::hdr::get(&headers, xhttp::E_TAG), "\"etag\"");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_TYPE), "text/plain");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_ENCODING), "gzip");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::EXPIRES), obj.expires.to_http_date());
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_TAG_COUNT), "2");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_OBJECT_TAGGING), "a=b&c=d");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_LENGTH), "100", "a reply that is no range carries the whole object");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_RANGE), "", "a reply that is no range names no range");

    // the same call for an object without any of the optional figures and without permission to read the tags
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, object(100), None, options()).await.unwrap();
    for name in [xhttp::E_TAG, xhttp::CONTENT_TYPE, xhttp::CONTENT_ENCODING, xhttp::EXPIRES, xhttp::AMZ_TAG_COUNT, xhttp::AMZ_OBJECT_TAGGING] {
        assert_eq!(xhttp::hdr::get(&headers, name), "", "{name} is not sent");
    }
}

#[tokio::test]
async fn the_tag_count_is_only_sent_to_a_call_that_may_read_it_and_only_for_a_real_tag_list() {
    let state = app();
    let env = env(state);
    let mut obj = object(10);
    obj.user_tags = "a=b&a=c".to_string();
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj.clone(), None, counting_options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_TAG_COUNT), "", "a tag list that repeats a key is no list to count");

    obj.user_tags.clear();
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj.clone(), None, counting_options()).await.unwrap();
    assert!(!headers.contains_key("x-amz-tagging-count"));

    obj.user_tags = "a=b".to_string();
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj.clone(), None, counting_options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_TAG_COUNT), "1");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_OBJECT_TAGGING), "", "the tags themselves need the tagging permission");

    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj, None, options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_TAG_COUNT), "", "a caller that may not read the tags learns no count");
}

#[tokio::test]
async fn a_ranged_reply_names_its_range_and_a_range_outside_the_object_is_refused() {
    let state = app();
    let env = env(state);
    let obj = object(100);

    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj.clone(), Some(HTTPRangeSpec { start: 10, end: 19, ..Default::default() }), options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_LENGTH), "10");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_RANGE), "bytes 10-19/100");

    // the last ten bytes of the same object
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj.clone(), Some(HTTPRangeSpec { is_suffix_length: true, start: -10, ..Default::default() }), options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_LENGTH), "10");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_RANGE), "bytes 90-99/100");

    // a part number asks for the range of that part
    let mut multipart = object(100);
    multipart.parts = vec![ObjectPartInfo { actual_size: 40, size: 40, ..Default::default() }, ObjectPartInfo { actual_size: 60, size: 60, ..Default::default() }];
    let mut opts = options();
    opts.part_number = 2;
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, multipart, None, opts).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_LENGTH), "60");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_RANGE), "bytes 40-99/100");

    // a range that starts behind the object is refused
    let mut headers = ::http::HeaderMap::new();
    assert!(set_object_headers(&env, &mut headers, obj, Some(HTTPRangeSpec { start: 200, end: -1, ..Default::default() }), options()).await.is_err(), "a range behind the object cannot be served");
}

#[tokio::test]
async fn object_headers_cannot_claim_sizes_for_damaged_compression_or_encryption_metadata() {
    use s3lite_types::reloc::{api_errors::TamperError, misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};
    let state = app();
    let env = env(state);
    let mut compressed = object(10);
    compressed.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into());
    let mut reply = ::http::HeaderMap::new();
    let error = set_object_headers(&env, &mut reply, compressed, None, options()).await.unwrap_err();
    assert!(error.to_string().to_ascii_lowercase().contains("size"), "{error}");
    assert!(!reply.contains_key("content-length"));

    let mut encrypted = object(40);
    encrypted.actual_size = Some(8);
    encrypted.user_defined.insert(s3lite_crypto::internal::crypto::META_IV.into(), "unreadable iv".into());
    encrypted.parts = vec![ObjectPartInfo { number: 1, size: 3, actual_size: 8, ..Default::default() }];
    let mut request = options();
    request.part_number = 1;
    let error = set_object_headers(&env, &mut reply, encrypted, None, request).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered), "{error}");
    assert!(!reply.contains_key("content-length"));
}

#[tokio::test]
async fn the_state_of_an_object_is_sent_with_its_version_its_replication_and_its_compression() {
    let state = app();
    let env = env(state);

    let mut plain = object(10);
    plain.version_id = NULL_VERSION_ID.to_string();
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, plain, None, options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_VERSION_ID), "", "the null version is no version to name");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_BUCKET_REPLICATION_STATUS), "", "an object no replication touched says nothing");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::SRV_COMPRESSED.get()), "", "an object that was never compressed says nothing");

    let mut replica = object(10);
    replica.version_id = "v1".to_string();
    replica.replication_status = (*replication::REPLICA).clone();
    replica.actual_size = Some(20);
    replica.user_defined = HashMap::from([(format!("{}compression", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX), "s3lite/gzip".to_string())]);
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, replica, None, options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_VERSION_ID), "v1");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_BUCKET_REPLICATION_STATUS), "REPLICA");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::SRV_COMPRESSED.get()), "gzip", "the algorithm of the compression is the last element of its path");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::CONTENT_LENGTH), "20", "a compressed object is measured by its decompressed size");

    // a transitioned object answers with the class the client is given
    let mut remote = object(10);
    remote.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.to_string();
    remote.transitioned_object.tier = "GLACIER".to_string();
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, remote, None, options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_STORAGE_CLASS), "GLACIER");

    // an object whose transition is not complete keeps its own class
    let mut pending = object(10);
    pending.transitioned_object.tier = "GLACIER".to_string();
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, pending, None, options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_STORAGE_CLASS), "", "an object still on the drives names no remote class");
}

#[tokio::test]
async fn the_lifecycle_of_the_bucket_predicts_the_expiry_and_a_bucket_without_one_says_nothing() {
    let state = app();
    let env = env(state);
    let document = lifecycle::Lifecycle::unmarshal_xml_bytes(br#"<LifecycleConfiguration><Rule><ID>expire</ID><Status>Enabled</Status><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#).unwrap();
    state.ilm.lifecycle_sys.svc_set(Some(Arc::new(OneLifecycle { bucket: "bucket".to_string(), document }) as Arc<dyn LifecycleSysHandle>));

    let mut obj = object(10);
    obj.is_latest = true;
    obj.mod_time = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj.clone(), None, options()).await.unwrap();
    let prediction = xhttp::hdr::get(&headers, xhttp::AMZ_EXPIRATION);
    assert!(prediction.starts_with("expiry-date=\"") && prediction.contains("rule-id=\"expire\""), "the expiry the rule predicts is sent with the name of the rule, got {prediction}");

    obj.bucket = "other".to_string();
    let mut headers = ::http::HeaderMap::new();
    set_object_headers(&env, &mut headers, obj, None, options()).await.unwrap();
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_EXPIRATION), "", "a bucket whose lifecycle cannot be read predicts nothing");
}
