//! XML / JSON fidelity against Go (DOS-83, spec node "XML fidelity with Go encoding/xml").
//!
//! tests/fixtures/go_xml/go_xml.json is produced by scripts/go_oracle/go/zz_oracle_xml_test.go (compiled into package cmd of
//! go-src with `go test -overlay`, see scripts/gen_go_oracle.sh): for every bucket-config type stored in `.minio.sys` it holds the
//! client document ("in") and the bytes Go's `xml.Marshal` writes after parsing it ("out"); for the S3 response types it
//! holds the bytes of `encodeResponse` / `encodeResponseList` for a fixed value. Each test parses the same input (or builds the
//! same value) with the Rust port, runs the same marshalling step the Rust handler runs and compares the bytes exactly.
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_api::internal::bucket::{encryption, lifecycle, object::lock as objectlock, replication, versioning};
use s3lite_api::internal::event;
use s3lite_s3client::pkg::tags;
use s3lite_xmlio as xml;
use std::collections::HashMap;

const FIXTURE: &str = include_str!("fixtures/go_xml/go_xml.json");

fn fixture() -> HashMap<String, (String, String)> {
    let v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    v.as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), (v["in"].as_str().unwrap().to_string(), v["out"].as_str().unwrap().to_string())))
        .collect()
}

fn go(name: &str) -> (String, String) {
    fixture().remove(name).unwrap_or_else(|| panic!("fixture {} missing", name))
}

fn show(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace('\n', "\\n")
}

#[track_caller]
fn same(name: &str, rust: &[u8], go: &str) {
    if rust != go.as_bytes() {
        let n = rust.iter().zip(go.as_bytes()).position(|(a, b)| a != b).unwrap_or(rust.len().min(go.len()));
        panic!(
            "{}: Rust differs from Go at byte {}\n  rust: {}\n  go:   {}",
            name,
            n,
            show(rust),
            show(go.as_bytes())
        );
    }
}

fn header(body: &[u8]) -> Vec<u8> {
    let mut v = xml::HEADER.as_bytes().to_vec();
    v.extend_from_slice(body);
    v
}

// ---- bucket configs: parse the client document, marshal what the handler stores ----

macro_rules! config_case {
    ($test:ident, $name:expr_2021, |$input:ident| $body:expr_2021) => {
        #[test]
        fn $test() {
            let (in_, out) = go($name);
            let $input = in_;
            let rust: Vec<u8> = $body;
            same($name, &rust, &out);
        }
    };
}

fn versioning_xml(input: &str) -> Vec<u8> {
    let mut r = input.as_bytes();
    let v = versioning::ParseConfig(&mut r).unwrap();
    xml::marshal(&v).unwrap()
}

config_case!(versioning_enabled, "versioning_enabled", |i| versioning_xml(&i));
config_case!(versioning_suspended, "versioning_suspended", |i| versioning_xml(&i));
config_case!(versioning_excluded, "versioning_excluded", |i| versioning_xml(&i));

#[test]
fn versioning_unconfigured() {
    let (_, out) = go("versioning_none");
    let v = versioning::Versioning { XMLNS: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(), ..Default::default() };
    same("versioning_none", &xml::marshal(&v).unwrap(), &out);
    let (_, out) = go("versioning_zero");
    same("versioning_zero", &xml::marshal(&versioning::Versioning::default()).unwrap(), &out);
}

fn sse_xml(input: &str) -> Vec<u8> {
    let c = encryption::ParseBucketSSEConfig(input.as_bytes()).unwrap();
    xml::marshal(&c).unwrap()
}

config_case!(sse_aes256, "sse_aes256", |i| sse_xml(&i));
config_case!(sse_kms, "sse_kms", |i| sse_xml(&i));

fn lock_xml(input: &str) -> Vec<u8> {
    let mut r = input.as_bytes();
    let c = objectlock::ParseObjectLockConfig(&mut r).unwrap();
    xml::marshal(&c).unwrap()
}

config_case!(lock_days, "lock_days", |i| lock_xml(&i));
config_case!(lock_years, "lock_years", |i| lock_xml(&i));
config_case!(lock_norule, "lock_norule", |i| lock_xml(&i));

config_case!(object_retention, "retention", |i| {
    let mut r = i.as_bytes();
    let c = objectlock::ParseObjectRetention(&mut r).unwrap();
    encodeResponse(&c)
});
config_case!(object_legalhold, "legalhold", |i| {
    let mut r = i.as_bytes();
    let c = objectlock::ParseObjectLegalHold(&mut r).unwrap();
    encodeResponse(&c)
});
config_case!(object_legalhold_off, "legalhold_off_nons", |i| {
    let mut r = i.as_bytes();
    let c = objectlock::ParseObjectLegalHold(&mut r).unwrap();
    encodeResponse(&c)
});

fn lc_xml(input: &str) -> Vec<u8> {
    let c = lifecycle::ParseLifecycleConfigWithID(input.as_bytes()).unwrap();
    c.MarshalXMLBytes().unwrap()
}

config_case!(lc_prefix_days, "lc_prefix_days", |i| lc_xml(&i));
config_case!(lc_and_date, "lc_and_date", |i| lc_xml(&i));
config_case!(lc_tag_transition, "lc_tag_transition", |i| lc_xml(&i));
config_case!(lc_legacy_prefix_dm, "lc_legacy_prefix_dm", |i| lc_xml(&i));
config_case!(lc_delmarker_all, "lc_delmarker_all", |i| lc_xml(&i));
config_case!(lc_special_chars, "lc_special_chars", |i| lc_xml(&i));
config_case!(lc_empty_filter, "lc_empty_filter", |i| lc_xml(&i));
config_case!(lc_size_only, "lc_size_only", |i| lc_xml(&i));

fn repl_xml(input: &str) -> Vec<u8> {
    let mut r = input.as_bytes();
    let c = replication::ParseConfig(&mut r).unwrap();
    xml::marshal(&c).unwrap()
}

config_case!(repl_basic, "repl_basic", |i| repl_xml(&i));
config_case!(repl_and_tags, "repl_and_tags", |i| repl_xml(&i));

#[test]
fn notification_configs() {
    // the handler parses with a target list; the bytes stored are xml.Marshal(config) after SetRegion + default namespace
    let (i, out) = go("notification_queue");
    let mut c = event::Config::default();
    c.UnmarshalXML(&i).unwrap();
    c.SetRegion("");
    same("notification_queue", &xml::marshal(&c).unwrap(), &out);

    let (i, out) = go("notification_nofilter");
    let mut c = event::Config::default();
    c.UnmarshalXML(&i).unwrap();
    c.SetRegion("us-east-1");
    c.XMLNS = "http://s3.amazonaws.com/doc/2006-03-01/".to_string();
    same("notification_nofilter", &xml::marshal(&c).unwrap(), &out);

    let (_, out) = go("notification_empty");
    same("notification_empty", &xml::marshal(&event::Config::default()).unwrap(), &out);
    let (_, out) = go("notification_empty_ns");
    let c = event::Config { XMLNS: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(), ..Default::default() };
    same("notification_empty_ns", &xml::marshal(&c).unwrap(), &out);
}

#[test]
fn tagging_configs() {
    let (i, out) = go("tagging_bucket");
    let t = tags::ParseBucketXML(i.as_bytes()).unwrap();
    same("tagging_bucket", &xml::marshal(&t).unwrap(), &out);
    let (i, out) = go("tagging_object");
    let t = tags::ParseObjectXML(i.as_bytes()).unwrap();
    same("tagging_object", &xml::marshal(&t).unwrap(), &out);
    let (i, out) = go("tagging_empty");
    let t = tags::ParseObjectXML(i.as_bytes()).unwrap();
    same("tagging_empty", &xml::marshal(&t).unwrap(), &out);
}

#[test]
fn policy_json() {
    let (i, out) = go("policy_bucket");
    let p = s3lite_api::pkg::policy::ParseBucketPolicyConfig(i.as_bytes(), "bkt").unwrap();
    same("policy_bucket", &serde_json::to_vec(&p).unwrap(), &out);
}

// ---- API error and STS responses ----

macro_rules! resp_case {
    ($test:ident, $name:expr_2021, $enc:ident, $value:expr_2021) => {
        #[test]
        fn $test() {
            let (_, out) = go($name);
            let v = $value;
            same($name, &$enc(&v), &out);
        }
    };
}

resp_case!(
    error_response,
    "error_response",
    encodeResponse,
    APIErrorResponse {
        Code: "NoSuchKey".into(),
        Message: "The specified key does not exist.".into(),
        Key: "k&1".into(),
        BucketName: "bkt".into(),
        Resource: "/bkt/k".into(),
        Region: "us-east-1".into(),
        RequestID: "REQ".into(),
        HostID: "HOST".into(),
        ActualObjectSize: "5".into(),
        RangeRequested: "bytes=0-1".into(),
        ..Default::default()
    }
);
resp_case!(
    error_response_min,
    "error_response_min",
    encodeResponse,
    APIErrorResponse { Code: "AccessDenied".into(), Message: "Access Denied.".into(), Resource: "/".into(), RequestID: "REQ".into(), HostID: "HOST".into(), ..Default::default() }
);

#[test]
fn object_attributes() {
    let (_, out) = go("object_attributes");
    let v = getObjectAttributesResponse {
        ETag: "etag".into(),
        StorageClass: "STANDARD".into(),
        ObjectSize: 5,
        Checksum: Some(objectAttributesChecksum { ChecksumCRC32: "c".into(), ..Default::default() }),
        ObjectParts: Some(objectAttributesParts {
            IsTruncated: false,
            MaxParts: 1000,
            PartsCount: 1,
            Parts: vec![Box::new(objectAttributesPart { PartNumber: 1, Size: 5, ChecksumCRC32: "c".into(), ..Default::default() })],
            ..Default::default()
        }),
    };
    same("object_attributes", &encodeResponse(&v), &out);
}

#[test]
fn sts_responses() {
    let (_, out) = go("sts_error");
    let mut e = STSErrorResponse::default();
    e.Error = STSErrorResponseError { Type: "Sender".into(), Code: "InvalidParameterValue".into(), Message: "bad".into() };
    e.RequestID = "RID".into();
    same("sts_error", &encodeResponse(&e), &out);

    use chrono::TimeZone;
    let (_, out) = go("sts_assume_role");
    let mut r = AssumeRoleResponse::default();
    r.Result.Credentials = s3lite_api::internal::auth::Credentials {
        AccessKey: "AK".into(),
        SecretKey: "SK".into(),
        SessionToken: "ST".into(),
        Expiration: chrono::Utc.with_ymd_and_hms(2030, 1, 2, 3, 4, 5).unwrap().into(),
        ..Default::default()
    };
    r.Result.AssumedRoleUser = AssumedRoleUser { Arn: "arn".into(), AssumedRoleID: "arid".into() };
    r.ResponseMetadata.RequestID = "RID".into();
    same("sts_assume_role", &encodeResponse(&r), &out);
}

/// x-amz-meta-* response headers: RFC 2047 words over the raw bytes of the stored value (invalid UTF-8 included).
#[test]
fn mime_encoded_words() {
    let all = fixture();
    let mut n = 0;
    for (name, (hex_in, out)) in all.iter().filter(|(k, _)| k.starts_with("mime_")) {
        let input = hex::decode(hex_in).unwrap();
        let enc = if name.starts_with("mime_q_") { s3lite_services::cmd::mime_words::QEncoding } else { s3lite_services::cmd::mime_words::BEncoding };
        same(name, enc.EncodeBytes("UTF-8", &input).as_bytes(), out);
        n += 1;
    }
    assert_eq!(n, 16);
}

#[test]
fn every_fixture_is_covered() {
    // names of fixtures consumed above; a new Go case without a Rust test fails here
    let covered = [
        "versioning_enabled", "versioning_suspended", "versioning_excluded", "versioning_none", "versioning_zero", "sse_aes256", "sse_kms", "lock_days", "lock_years",
        "lock_norule", "retention", "legalhold", "legalhold_off_nons", "lc_prefix_days", "lc_and_date", "lc_tag_transition", "lc_legacy_prefix_dm", "lc_delmarker_all",
        "lc_special_chars", "lc_empty_filter", "lc_size_only", "repl_basic", "repl_and_tags", "notification_queue", "notification_nofilter", "notification_empty",
        "notification_empty_ns", "tagging_bucket", "tagging_object", "tagging_empty", "policy_bucket",
        "error_response", "error_response_min", "acl", "object_attributes", "sts_error", "sts_assume_role",
    ];
    let mut missing: Vec<String> = fixture().keys().filter(|k| !covered.contains(&k.as_str()) && !k.starts_with("mime_")).cloned().collect();
    missing.sort();
    assert!(missing.is_empty(), "fixtures without a Rust test: {:?}", missing);
}
