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
    let (_, out) = go("object_tagging_resp");
    let o = objectTagging { TagSet: Some(ObjectTagSet { Tags: vec![tags::Tag { Key: "a".into(), Value: "b".into() }] }), ..Default::default() };
    same("object_tagging_resp", &encodeResponse(&o), &out);
}

#[test]
fn policy_json() {
    let (i, out) = go("policy_bucket");
    let p = s3lite_api::pkg::policy::ParseBucketPolicyConfig(i.as_bytes(), "bkt").unwrap();
    same("policy_bucket", &serde_json::to_vec(&p).unwrap(), &out);
}

// ---- S3 responses ----

fn owner(id: &str, dn: &str) -> Owner {
    Owner { ID: id.into(), DisplayName: dn.into() }
}

fn obj(k: &str) -> Object {
    Object { Key: k.into(), LastModified: "2020-01-02T03:04:05.000Z".into(), ETag: "\"d41d8cd98f00b204e9800998ecf8427e\"".into(), Size: 12, StorageClass: "STANDARD".into(), ..Default::default() }
}

fn owned_obj() -> Object {
    let mut o = obj("owned");
    o.Owner = Some(owner("oid", "odn"));
    o.UserTags = "a=b&c=d".into();
    let mut m = Metadata::default();
    m.Set("X-Amz-Meta-Foo", "bar<baz");
    m.Set("content-type", "text/plain");
    o.UserMetadata = Some(m);
    o.Internal = Some(ObjectInternalInfo { K: 2, M: 2 });
    o
}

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

resp_case!(location_empty, "location_empty", encodeResponse, LocationResponse::default());
resp_case!(location_region, "location_region", encodeResponse, LocationResponse { Location: "eu-west-1".into(), ..Default::default() });
resp_case!(policy_status, "policy_status", encodeResponse, PolicyStatus { IsPublic: "FALSE".into(), ..Default::default() });

fn list_buckets(buckets: Vec<Bucket>, id: &str) -> ListBucketsResponse {
    ListBucketsResponse { Owner: owner(id, "minio"), Buckets: ListBucketsResponse_Buckets { Buckets: buckets }, ..Default::default() }
}

resp_case!(
    list_buckets_two,
    "list_buckets",
    encodeResponse,
    list_buckets(
        vec![
            Bucket { Name: "a".into(), CreationDate: "2020-01-02T03:04:05.000Z".into() },
            Bucket { Name: "b&c".into(), CreationDate: "2021-01-02T03:04:05.000Z".into() }
        ],
        "02d6176db174dc93cb1b899f7c6078f08654445fe8cf1b6ce98d8855f66bdbf4"
    )
);
resp_case!(list_buckets_none, "list_buckets_empty", encodeResponse, list_buckets(vec![], "id"));

fn list_v1() -> ListObjectsResponse {
    ListObjectsResponse {
        Name: "bkt".into(),
        Prefix: "p&q".into(),
        Marker: "m".into(),
        NextMarker: "nm".into(),
        MaxKeys: 1000,
        Delimiter: "/".into(),
        IsTruncated: true,
        Contents: vec![obj("a\"b'c"), owned_obj(), obj("tab\there\nnl")],
        CommonPrefixes: vec![CommonPrefix { Prefix: "dir/".into() }],
        EncodingType: "url".into(),
        ..Default::default()
    }
}

resp_case!(list_objects_v1, "list_objects_v1", encodeResponseList, list_v1());
resp_case!(list_objects_v1_empty, "list_objects_v1_empty", encodeResponseList, ListObjectsResponse { Name: "bkt".into(), MaxKeys: 1000, ..Default::default() });
resp_case!(
    list_objects_v1_xxml,
    "list_objects_v1_xxml",
    encodeResponseList,
    ListObjectsResponse { Name: "bkt".into(), MaxKeys: 1000, Contents: vec![owned_obj()], ..Default::default() }
);
resp_case!(
    list_objects_v2,
    "list_objects_v2",
    encodeResponseList,
    ListObjectsV2Response {
        Name: "bkt".into(),
        StartAfter: "sa".into(),
        ContinuationToken: "ct".into(),
        NextContinuationToken: "nct".into(),
        KeyCount: 3,
        MaxKeys: 1000,
        Delimiter: "/".into(),
        IsTruncated: true,
        Contents: vec![obj("a"), owned_obj()],
        CommonPrefixes: vec![CommonPrefix { Prefix: "d1/".into() }, CommonPrefix { Prefix: "d2/".into() }],
        ..Default::default()
    }
);
resp_case!(list_objects_v2_empty, "list_objects_v2_empty", encodeResponseList, ListObjectsV2Response { Name: "bkt".into(), MaxKeys: 1000, ..Default::default() });
resp_case!(
    list_objects_v2_ctrl,
    "list_objects_v2_ctrl",
    encodeResponseList,
    ListObjectsV2Response {
        Name: "bkt".into(),
        MaxKeys: 1000,
        KeyCount: 1,
        Contents: vec![obj("ctl\u{1}\u{2}\u{3}\u{4}\u{5}\u{6}\u{7}\u{8}\u{b}\u{c}\u{e}\u{1f} end"), obj("q\"'&<>\t\n\r")],
        ..Default::default()
    }
);

resp_case!(
    list_versions,
    "list_versions",
    encodeResponseList,
    ListVersionsResponse {
        Name: "bkt".into(),
        Prefix: "p".into(),
        KeyMarker: "km".into(),
        NextKeyMarker: "nkm".into(),
        NextVersionIDMarker: "nv".into(),
        VersionIDMarker: "vm".into(),
        MaxKeys: 1000,
        Delimiter: "/".into(),
        IsTruncated: true,
        CommonPrefixes: vec![CommonPrefix { Prefix: "c/".into() }],
        Versions: vec![
            ObjectVersion { Object: obj("ver"), IsLatest: true, VersionID: "11111111-2222-3333-4444-555555555555".into(), isDeleteMarker: false },
            ObjectVersion {
                Object: Object { Key: "gone".into(), LastModified: "2020-01-02T03:04:05.000Z".into(), Owner: Some(owner("oid", "odn")), ..Default::default() },
                IsLatest: false,
                VersionID: "null".into(),
                isDeleteMarker: true
            },
        ],
        EncodingType: "url".into(),
        ..Default::default()
    }
);
resp_case!(list_versions_empty, "list_versions_empty", encodeResponseList, ListVersionsResponse { Name: "bkt".into(), MaxKeys: 1000, ..Default::default() });

resp_case!(
    list_parts,
    "list_parts",
    encodeResponse,
    ListPartsResponse {
        Bucket: "bkt".into(),
        Key: "obj".into(),
        UploadID: "uid".into(),
        Initiator: owner("i", "d"),
        Owner: owner("o", "d"),
        StorageClass: "STANDARD".into(),
        PartNumberMarker: 1,
        NextPartNumberMarker: 3,
        MaxParts: 1000,
        IsTruncated: true,
        ChecksumAlgorithm: "CRC32C".into(),
        ChecksumType: "COMPOSITE".into(),
        Parts: vec![
            Part { PartNumber: 1, LastModified: "2020-01-02T03:04:05.000Z".into(), ETag: "\"e1\"".into(), Size: 5242880, ChecksumCRC32C: "abcd".into(), ..Default::default() },
            Part { PartNumber: 2, LastModified: "2020-01-02T03:04:05.000Z".into(), ETag: "\"e2\"".into(), Size: 1, ..Default::default() }
        ],
        ..Default::default()
    }
);
resp_case!(list_parts_empty, "list_parts_empty", encodeResponse, ListPartsResponse { Bucket: "bkt".into(), Key: "obj".into(), UploadID: "uid".into(), MaxParts: 1000, ..Default::default() });
resp_case!(
    list_uploads,
    "list_uploads",
    encodeResponse,
    ListMultipartUploadsResponse {
        Bucket: "bkt".into(),
        KeyMarker: "km".into(),
        UploadIDMarker: "um".into(),
        NextKeyMarker: "nk".into(),
        NextUploadIDMarker: "nu".into(),
        Delimiter: "/".into(),
        Prefix: "pre".into(),
        EncodingType: "url".into(),
        MaxUploads: 1000,
        IsTruncated: true,
        Uploads: vec![Upload {
            Key: "k".into(),
            UploadID: "u".into(),
            Initiator: owner("i", "d"),
            Owner: owner("o", "d"),
            StorageClass: "STANDARD".into(),
            Initiated: "2020-01-02T03:04:05.000Z".into()
        }],
        CommonPrefixes: vec![CommonPrefix { Prefix: "cp/".into() }],
        ..Default::default()
    }
);
resp_case!(list_uploads_empty, "list_uploads_empty", encodeResponse, ListMultipartUploadsResponse { Bucket: "bkt".into(), MaxUploads: 1000, ..Default::default() });

resp_case!(
    copy_object,
    "copy_object",
    encodeResponse,
    CopyObjectResponse { LastModified: "2020-01-02T03:04:05.000Z".into(), ETag: "\"etag\"".into(), ChecksumSHA256: "sha".into(), ChecksumType: "FULL_OBJECT".into(), ..Default::default() }
);
resp_case!(copy_object_plain, "copy_object_plain", encodeResponse, CopyObjectResponse { LastModified: "2020-01-02T03:04:05.000Z".into(), ETag: "\"etag\"".into(), ..Default::default() });
resp_case!(
    copy_part,
    "copy_part",
    encodeResponse,
    CopyObjectPartResponse { LastModified: "2020-01-02T03:04:05.000Z".into(), ETag: "\"etag\"".into(), ChecksumCRC32: "crc".into(), ..Default::default() }
);
resp_case!(initiate_mpu, "initiate_mpu", encodeResponse, InitiateMultipartUploadResponse { Bucket: "bkt".into(), Key: "a&b".into(), UploadID: "uid".into(), ..Default::default() });
resp_case!(
    complete_mpu,
    "complete_mpu",
    encodeResponse,
    CompleteMultipartUploadResponse {
        Location: "http://localhost:9000/bkt/obj".into(),
        Bucket: "bkt".into(),
        Key: "obj".into(),
        ETag: "\"etag-3\"".into(),
        ChecksumType: "COMPOSITE".into(),
        ChecksumCRC32: "c".into(),
        ..Default::default()
    }
);
resp_case!(
    complete_mpu_plain,
    "complete_mpu_plain",
    encodeResponse,
    CompleteMultipartUploadResponse { Location: "l".into(), Bucket: "bkt".into(), Key: "obj".into(), ETag: "\"etag-3\"".into(), ..Default::default() }
);

resp_case!(
    delete_result,
    "delete_result",
    encodeResponse,
    DeleteObjectsResponse {
        DeletedObjects: vec![
            DeletedObject { ObjectName: "a".into(), VersionID: "v1".into(), ..Default::default() },
            DeletedObject { ObjectName: "b".into(), DeleteMarker: true, DeleteMarkerVersionID: "dmv".into(), ..Default::default() },
            DeletedObject { ObjectName: "c".into(), ..Default::default() }
        ],
        Errors: vec![DeleteError { Code: "AccessDenied".into(), Message: "Access Denied.".into(), Key: "d".into(), VersionID: "v2".into() }],
        ..Default::default()
    }
);
resp_case!(delete_result_empty, "delete_result_empty", encodeResponse, DeleteObjectsResponse::default());
resp_case!(
    delete_result_errors_only,
    "delete_result_errors_only",
    encodeResponse,
    DeleteObjectsResponse { Errors: vec![DeleteError { Code: "InternalError".into(), Message: "m".into(), Key: "k".into(), VersionID: "".into() }], ..Default::default() }
);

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
resp_case!(post_response, "post_response", encodeResponse, PostResponse { Bucket: "bkt".into(), Key: "k".into(), ETag: "\"e\"".into(), Location: "http://h/bkt/k".into() });

#[test]
fn acl() {
    let (_, out) = go("acl");
    let mut a = accessControlPolicy::default();
    a.Owner = owner("02d6176db174dc93cb1b899f7c6078f08654445fe8cf1b6ce98d8855f66bdbf4", "minio");
    a.AccessControlList.Grants.push(grant {
        Grantee: grantee {
            XMLNS: "http://www.w3.org/2001/XMLSchema-instance".into(),
            XMLXSI: "CanonicalUser".into(),
            Type: "CanonicalUser".into(),
            ID: "02d6176db174dc93cb1b899f7c6078f08654445fe8cf1b6ce98d8855f66bdbf4".into(),
            DisplayName: "minio".into(),
            URI: "".into(),
        },
        Permission: "FULL_CONTROL".into(),
    });
    // the ACL handlers use xml.NewEncoder(w).Encode(acl): no XML header
    same("acl", &xml::marshal(&a).unwrap(), &out);
}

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

/// The value a non UTF-8 header byte string takes inside the server (escaped String) must give the same words as the raw
/// bytes, through the helper api_headers.rs uses.
#[test]
fn mime_through_header_escape() {
    use s3lite_api::vendor::net_textproto::{HeaderValueBytes, HeaderValueString};
    let (hex_in, out) = go("mime_q_a");
    let raw = hex::decode(hex_in).unwrap();
    let escaped = HeaderValueString(&raw);
    assert_ne!(escaped.as_bytes(), &raw[..], "the escaped spelling is not the raw bytes");
    let back = HeaderValueBytes(&escaped).into_owned();
    assert_eq!(back, raw);
    // api_headers.rs hands the escaped String to EncodeGoStr
    same("mime_q_a via header escape", s3lite_services::cmd::mime_words::QEncoding.EncodeGoStr("UTF-8", &escaped).as_bytes(), &out);
}

#[test]
fn every_fixture_is_covered() {
    // names of fixtures consumed above; a new Go case without a Rust test fails here
    let covered = [
        "versioning_enabled", "versioning_suspended", "versioning_excluded", "versioning_none", "versioning_zero", "sse_aes256", "sse_kms", "lock_days", "lock_years",
        "lock_norule", "retention", "legalhold", "legalhold_off_nons", "lc_prefix_days", "lc_and_date", "lc_tag_transition", "lc_legacy_prefix_dm", "lc_delmarker_all",
        "lc_special_chars", "lc_empty_filter", "lc_size_only", "repl_basic", "repl_and_tags", "notification_queue", "notification_nofilter", "notification_empty",
        "notification_empty_ns", "tagging_bucket", "tagging_object", "tagging_empty", "object_tagging_resp", "policy_bucket", "location_empty", "location_region",
        "policy_status", "list_buckets", "list_buckets_empty", "list_objects_v1", "list_objects_v1_empty", "list_objects_v1_xxml", "list_objects_v2",
        "list_objects_v2_empty", "list_objects_v2_ctrl", "list_versions", "list_versions_empty", "list_parts", "list_parts_empty", "list_uploads", "list_uploads_empty",
        "copy_object", "copy_object_plain", "copy_part", "initiate_mpu", "complete_mpu", "complete_mpu_plain", "delete_result", "delete_result_empty",
        "delete_result_errors_only", "error_response", "error_response_min", "post_response", "acl", "object_attributes", "sts_error", "sts_assume_role",
    ];
    let mut missing: Vec<String> = fixture().keys().filter(|k| !covered.contains(&k.as_str()) && !k.starts_with("mime_")).cloned().collect();
    missing.sort();
    assert!(missing.is_empty(), "fixtures without a Rust test: {:?}", missing);
}
