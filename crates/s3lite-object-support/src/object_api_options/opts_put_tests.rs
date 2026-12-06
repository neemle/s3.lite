//! The options of a write, a copy and a completion as the headers of a request and the trust of the caller decide them.
use super::*;
use s3lite_service_core::cmd::{ReplicaTrust, ReplicationTrust, ReqHead};

fn headers_of(pairs: &[(&str, &str)]) -> ::http::HeaderMap {
    let mut headers = ::http::HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    headers
}

fn head_of(pairs: &[(&str, &str)]) -> ReqHead {
    ReqHead::new(&::http::Method::PUT, &::http::Uri::from_static("/b/o"), &headers_of(pairs), "", false)
}

fn trusted() -> Ctx {
    Ctx::background().with_value(ReplicationTrust(true))
}

const MOMENT: &str = "2024-05-06T07:08:09Z";

#[test]
fn a_time_is_read_in_rfc3339_and_a_header_without_one_gives_none() {
    assert_eq!(parse_rfc3339(MOMENT).unwrap().0.timestamp(), 1_714_979_289);
    assert!(parse_rfc3339("yesterday").is_err());
    let headers = headers_of(&[(xhttp::SRV_SOURCE_M_TIME.get(), &format!(" {MOMENT} ")), ("x-empty", "  ")]);
    assert_eq!(parse_source_time(&headers, xhttp::SRV_SOURCE_M_TIME.get()).unwrap(), parse_rfc3339(MOMENT).unwrap());
    assert_eq!(parse_source_time(&headers, "x-empty").unwrap(), Timestamp::default());
    assert_eq!(parse_source_time(&headers, "x-absent").unwrap(), Timestamp::default());
    let broken = headers_of(&[("x-time", "soon")]);
    let error = parse_source_time(&broken, "x-time").unwrap_err().to_string();
    assert!(error.starts_with("Unable to parse x-time, failed with "), "{error}");
}

#[test]
fn a_caller_chosen_version_must_be_a_uuid_and_the_bucket_must_be_versioned() {
    assert!(check_put_version_id("", "b", "o", false).is_ok());
    assert!(check_put_version_id(NULL_VERSION_ID, "b", "o", false).is_ok());
    let uuid = "0b7a8a5e-0f4c-4a43-9a41-6c1a3e5d8b21";
    assert!(check_put_version_id(uuid, "b", "o", true).is_ok());
    let unversioned = check_put_version_id(uuid, "b", "o", false).unwrap_err().to_string();
    assert!(unversioned.contains("versioning not enabled on bucket=b"), "{unversioned}");
    let malformed = check_put_version_id("not-a-uuid", "b", "o", true).unwrap_err();
    assert!(s3lite_errkit::find::<_, InvalidVersionID>(&malformed).is_some(), "{malformed}");
}

#[test]
fn only_a_trusted_replication_source_sets_the_times_and_the_etag_of_a_write() {
    let headers = headers_of(&[
        (xhttp::SRV_SOURCE_M_TIME.get(), MOMENT),
        (xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get(), "2024-01-01T00:00:00Z"),
        (xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP.get(), "2024-02-01T00:00:00Z"),
        (xhttp::SRV_SOURCE_TAGGING_TIMESTAMP.get(), "2024-03-01T00:00:00Z"),
        (xhttp::SRV_SOURCE_E_TAG.get(), " abc "),
    ]);
    let plain = put_opts_from_headers(&headers, None, false).unwrap();
    assert!(!plain.replication_request);
    assert_eq!((plain.m_time, plain.preserve_e_tag.as_str()), (Timestamp::default(), ""));

    let replicated = put_opts_from_headers(&headers, Some(HashMap::from([("k".to_string(), "v".to_string())])), true).unwrap();
    assert!(replicated.replication_request);
    assert_eq!(replicated.m_time, parse_rfc3339(MOMENT).unwrap());
    assert_eq!(replicated.replication_source_retention_timestamp, parse_rfc3339("2024-01-01T00:00:00Z").unwrap());
    assert_eq!(replicated.replication_source_legalhold_timestamp, parse_rfc3339("2024-02-01T00:00:00Z").unwrap());
    assert_eq!(replicated.replication_source_tagging_timestamp, parse_rfc3339("2024-03-01T00:00:00Z").unwrap());
    assert_eq!(replicated.preserve_e_tag, "abc");
    assert_eq!(replicated.user_defined.get("k").map(String::as_str), Some("v"));

    let broken = headers_of(&[(xhttp::SRV_SOURCE_M_TIME.get(), "soon")]);
    assert!(put_opts_from_headers(&broken, None, true).is_err());
    assert!(put_opts_from_headers(&broken, None, false).is_ok(), "an untrusted caller's times are not read");
}

#[test]
fn a_write_that_asks_for_sse_kms_carries_the_key_and_the_metadata() {
    let headers = headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "test-key")]);
    let options = put_opts_from_headers(&headers, Some(HashMap::from([("k".to_string(), "v".to_string())])), false).unwrap();
    assert!(options.server_side_encryption.is_some());
    assert_eq!(options.user_defined.get("k").map(String::as_str), Some("v"));
    let with_context = headers_of(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "test-key"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, "eyJidWNrZXQiOiJiIn0="),
    ]);
    assert!(put_opts_from_headers(&with_context, None, false).unwrap().server_side_encryption.is_some());
    let bad_context = headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, "!!")]);
    assert!(put_opts_from_headers(&bad_context, None, false).is_err());
}

#[test]
fn a_copy_source_is_a_replica_request_only_for_a_trusted_replica() {
    let head = head_of(&[]);
    assert!(!copy_src_opts(&Ctx::background(), &head, "b", "o").unwrap().replication_request);
    assert!(copy_src_opts(&Ctx::background().with_value(ReplicaTrust(true)), &head, "b", "o").unwrap().replication_request);
}

#[test]
fn the_completion_of_an_upload_takes_the_checksum_type_and_the_replication_details_of_a_trusted_caller() {
    let head = head_of(&[
        (xhttp::SRV_SOURCE_M_TIME.get(), MOMENT),
        (xhttp::AMZ_CHECKSUM_TYPE, xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE),
        (xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE.get(), "1234"),
        (REPLICATION_SSEC_CHECKSUM_HEADER.get(), "c2VjcmV0"),
    ]);
    let plain = complete_multipart_opts(&Ctx::background(), &head, "b", "o").unwrap();
    assert!(!plain.replication_request && plain.m_time == Timestamp::default() && plain.user_defined.is_empty());
    assert_eq!(plain.want_checksum_type, xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE);

    let replicated = complete_multipart_opts(&trusted(), &head, "b", "o").unwrap();
    assert!(replicated.replication_request);
    assert_eq!(replicated.m_time, parse_rfc3339(MOMENT).unwrap());
    assert_eq!(replicated.user_defined.get(&format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size")).map(String::as_str), Some("1234"));
    assert_eq!(replicated.user_defined.get(REPLICATION_SSEC_CHECKSUM_HEADER.get()).map(String::as_str), Some("c2VjcmV0"));

    let without_ssec = head_of(&[(xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE.get(), "5")]);
    assert!(!complete_multipart_opts(&trusted(), &without_ssec, "b", "o").unwrap().user_defined.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER.get()));
    let wrong_type = head_of(&[(xhttp::AMZ_CHECKSUM_TYPE, "SOMETHING")]);
    assert!(complete_multipart_opts(&Ctx::background(), &wrong_type, "b", "o").is_err());
    let wrong_time = head_of(&[(xhttp::SRV_SOURCE_M_TIME.get(), "soon")]);
    assert!(complete_multipart_opts(&trusted(), &wrong_time, "b", "o").is_err());
}

struct Versioning {
    enabled: bool,
    suspended: bool,
}

s3lite_service_core::impl_hub_any!(Versioning);

#[async_trait::async_trait]
impl s3lite_service_core::cmd::BucketVersioningQueries for Versioning {
    async fn enabled(&self, _bucket: &str) -> bool {
        self.enabled
    }
    async fn prefix_enabled(&self, _bucket: &str, _prefix: &str) -> bool {
        self.enabled
    }
    async fn suspended(&self, _bucket: &str) -> bool {
        self.suspended
    }
    async fn prefix_suspended(&self, _bucket: &str, _prefix: &str) -> bool {
        self.suspended
    }
    async fn get_value(&self, _bucket: &str) -> Result<s3lite_service_core::internal::bucket::versioning::Versioning> {
        Ok(Default::default())
    }
}

fn state_with(enabled: bool, suspended: bool) -> s3lite_service_core::cmd::AppState {
    let app = s3lite_service_core::cmd::AppState::new();
    *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(Versioning { enabled, suspended }));
    app
}

fn head_to(target: &str, pairs: &[(&str, &str)]) -> ReqHead {
    ReqHead::new(&::http::Method::PUT, &target.parse::<::http::Uri>().unwrap(), &headers_of(pairs), "", false)
}

const VERSION: &str = "0b7a8a5e-0f4c-4a43-9a41-6c1a3e5d8b21";

#[tokio::test]
async fn a_delete_takes_the_force_flag_the_bucket_suspension_and_the_null_version_of_a_directory() {
    let app = state_with(true, true);
    let plain = del_opts(&app.buckets, &Ctx::background(), &head_to("/b/o", &[]), "b", "o").await.unwrap();
    assert!(!plain.delete_prefix && plain.version_suspended && plain.version_id.is_empty());
    let forced = del_opts(&app.buckets, &Ctx::background(), &head_to("/b/o", &[(xhttp::SRV_FORCE_DELETE.get(), "true")]), "b", "o").await.unwrap();
    assert!(forced.delete_prefix);
    assert!(del_opts(&app.buckets, &Ctx::background(), &head_to("/b/o", &[(xhttp::SRV_FORCE_DELETE.get(), "perhaps")]), "b", "o").await.is_err());
    let directory = del_opts(&app.buckets, &Ctx::background(), &head_to("/b/d/", &[]), "b", "d/").await.unwrap();
    assert_eq!(directory.version_id, NULL_VERSION_ID);
    let replicated = del_opts(&app.buckets, &trusted(), &head_to("/b/o", &[(xhttp::SRV_SOURCE_M_TIME.get(), MOMENT)]), "b", "o").await.unwrap();
    assert_eq!(replicated.m_time, parse_rfc3339(MOMENT).unwrap());
    assert!(del_opts(&app.buckets, &trusted(), &head_to("/b/o", &[(xhttp::SRV_SOURCE_M_TIME.get(), "soon")]), "b", "o").await.is_err());
}

#[tokio::test]
async fn a_write_names_its_version_only_for_a_trusted_replication_on_a_versioned_bucket() {
    let versioned = state_with(true, false);
    let object = ObjRef { bucket: "b", object: "o" };
    let target = format!("/b/o?versionId={VERSION}");
    let plain = put_opts_from_req(&versioned.buckets, &Ctx::background(), &head_to("/b/o", &[]), object, None).await.unwrap();
    assert!(plain.versioned && !plain.version_suspended && plain.version_id.is_empty());
    let refused = put_opts_from_req(&versioned.buckets, &Ctx::background(), &head_to(&target, &[]), object, None).await.err().expect("an error");
    assert!(s3lite_errkit::has(&refused, &AuthTokenError::Authentication), "{refused}");
    let replicated = put_opts_from_req(&versioned.buckets, &trusted(), &head_to(&target, &[]), object, None).await.unwrap();
    assert_eq!(replicated.version_id, VERSION);
    let unversioned = state_with(false, false);
    assert!(put_opts_from_req(&unversioned.buckets, &trusted(), &head_to(&target, &[]), object, None).await.is_err());
    let directory = put_opts_from_req(&versioned.buckets, &Ctx::background(), &head_to("/b/d/", &[]), ObjRef { bucket: "b", object: "d/" }, None).await.unwrap();
    assert_eq!(directory.version_id, NULL_VERSION_ID);
    let bad_header = head_to("/b/o", &[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, "!!")]);
    assert!(put_opts_from_req(&versioned.buckets, &Ctx::background(), &bad_header, object, None).await.is_err());
}

#[tokio::test]
async fn the_destination_of_a_copy_is_a_write_with_a_valid_content_checksum() {
    let app = state_with(false, false);
    let object = ObjRef { bucket: "b", object: "o" };
    assert!(copy_dst_opts(&app.buckets, &Ctx::background(), &head_to("/b/o", &[]), object, None).await.is_ok());
    let bad = head_to("/b/o", &[("x-amz-checksum-crc32", "***")]);
    assert!(copy_dst_opts(&app.buckets, &Ctx::background(), &bad, object, None).await.is_err());
}

const SSEC_KEY: &str = "a2tra2tra2tra2tra2tra2tra2tra2tra2tra2tra2s=";
const SSEC_KEY_MD5: &str = "mT2HRsMGJ5IX5C+0rreZ8Q==";

fn customer_key_headers() -> Vec<(&'static str, &'static str)> {
    vec![
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, SSEC_KEY),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, SSEC_KEY_MD5),
    ]
}

#[test]
fn a_customer_key_without_its_parts_refuses_the_write_the_copy_source_and_the_completion() {
    let half = [(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256")];
    assert!(put_opts_from_headers(&headers_of(&half), None, false).is_err());
    assert!(copy_src_opts(&Ctx::background(), &head_of(&half), "b", "o").is_err());
    let completion = complete_multipart_opts(&Ctx::background(), &head_of(&half), "b", "o").unwrap();
    assert!(completion.encrypt_fn.is_none(), "a key that cannot be read is not handed on");
    let bad_checksum = head_of(&[("x-amz-checksum-crc32", "***")]);
    assert!(complete_multipart_opts(&Ctx::background(), &bad_checksum, "b", "o").is_err());
}

#[test]
fn the_customer_key_of_an_upload_is_handed_to_the_completion() {
    let head = head_of(&customer_key_headers());
    let options = complete_multipart_opts(&Ctx::background(), &head, "b", "o").unwrap();
    let encrypt = options.encrypt_fn.expect("the key goes with the completion");
    assert_eq!(encrypt("base", b"data"), vec![b'k'; 32]);
    let plain = complete_multipart_opts(&Ctx::background(), &head_of(&[]), "b", "o").unwrap();
    assert!(plain.encrypt_fn.is_none());
}

#[tokio::test]
async fn a_version_asked_for_stays_when_the_object_is_a_directory_and_a_bad_request_fails_the_delete() {
    let app = state_with(true, false);
    let target = format!("/b/d/?versionId={VERSION}");
    let directory = del_opts(&app.buckets, &Ctx::background(), &head_to(&target, &[]), "b", "d/").await.unwrap();
    assert_eq!(directory.version_id, VERSION);
    assert!(del_opts(&app.buckets, &Ctx::background(), &head_to("/b/o?versionId=not-a-uuid", &[]), "b", "o").await.is_err());
    let written = put_opts_from_req(&app.buckets, &trusted(), &head_to(&target, &[]), ObjRef { bucket: "b", object: "d/" }, None).await.unwrap();
    assert_eq!(written.version_id, VERSION);
}

#[test]
fn a_replication_source_with_a_broken_timestamp_is_refused_whichever_timestamp_it_is() {
    for header in [xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get(), xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP.get(), xhttp::SRV_SOURCE_TAGGING_TIMESTAMP.get()] {
        assert!(put_opts_from_headers(&headers_of(&[(header, "soon")]), None, true).is_err(), "{header}");
    }
}
