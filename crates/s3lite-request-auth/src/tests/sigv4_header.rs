use crate::cmd::{ALGORITHM, ReqHead, header_values, parse_authorization, request_date, signed_headers};
use ::http::{HeaderMap, HeaderName, Method, Uri};
use s3lite_types::reloc::api_errors::{
    ERR_ACCESS_DENIED, ERR_AUTHORIZATION_HEADER_MALFORMED, ERR_MALFORMED_DATE, ERR_MISSING_DATE_HEADER, ERR_SIGNATURE_DOES_NOT_MATCH,
    ERR_SIGNATURE_VERSION_NOT_SUPPORTED, ERR_UNSIGNED_HEADERS,
};
use s3s_sigv4::CredentialV4;
use crate::cmd::Scope;
use crate::check_scope;
use s3lite_types::reloc::api_errors::{ERR_INVALID_ACCESS_KEY_ID, ERR_INVALID_SERVICE_S3, ERR_INVALID_SERVICE_STS};
use crate::auth_handler::{check_admin_request_auth_with, signed_sts_caller};
use crate::cmd::{AppState, AuthCtx, Payload, signed_header_names, verify_header_v4};
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::lowered::validate_admin_signature_with;
use bytes::Bytes;
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy::SERVER_INFO_ADMIN_ACTION;
use s3lite_types::reloc::api_errors::{ERR_ACCESS_KEY_DISABLED, ERR_NONE};
use sha2::{Digest, Sha256};

fn head(pairs: &[(&str, &str)]) -> ReqHead {
    request_head(&Method::GET, "/bucket/object", pairs)
}

fn request_head(method: &Method, target: &str, pairs: &[(&str, &str)]) -> ReqHead {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(method, &target.parse::<Uri>().unwrap(), &headers, "127.0.0.1:1", false)
}

const SIGNATURE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn authorization(algorithm: &str) -> String {
    format!("{algorithm} Credential=AKIAEXAMPLE/20240102/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-date, Signature={SIGNATURE}")
}

#[test]
fn an_authorization_header_is_parsed_or_refused_with_the_error_of_its_defect() {
    let ok = authorization(ALGORITHM);
    assert!(parse_authorization(&head(&[("authorization", &ok)])).is_ok());
    assert_eq!(parse_authorization(&head(&[])).err(), Some(ERR_ACCESS_DENIED));
    assert_eq!(parse_authorization(&head(&[("authorization", "AWS4-HMAC-SHA256 nonsense")])).err(), Some(ERR_AUTHORIZATION_HEADER_MALFORMED));
    let short_signature = authorization(ALGORITHM).replace(SIGNATURE, "abc");
    assert_eq!(parse_authorization(&head(&[("authorization", &short_signature)])).err(), Some(ERR_SIGNATURE_DOES_NOT_MATCH));
    let other_algorithm = authorization("AWS4-HMAC-SHA256A");
    assert_eq!(parse_authorization(&head(&[("authorization", &other_algorithm)])).err(), Some(ERR_SIGNATURE_VERSION_NOT_SUPPORTED));
}

#[test]
fn the_signed_headers_must_name_the_host_and_every_name_must_be_on_the_request() {
    let request = head(&[("host", "example.test"), ("x-amz-date", "20240102T000000Z")]);
    assert_eq!(signed_headers(&request, &["x-amz-date"]).err(), Some(ERR_UNSIGNED_HEADERS), "no host among the signed headers");
    assert_eq!(signed_headers(&request, &["host", "x-amz-meta-absent"]).err(), Some(ERR_UNSIGNED_HEADERS), "a signed header that is not on the request");
    assert_eq!(signed_headers(&request, &["host"]).err(), Some(ERR_UNSIGNED_HEADERS), "an x-amz header that is not signed");
    let pairs = signed_headers(&request, &["Host", "X-Amz-Date"]).unwrap();
    assert_eq!(pairs, vec![("host".to_string(), "example.test".to_string()), ("x-amz-date".to_string(), "20240102T000000Z".to_string())]);
}

#[test]
fn repeated_signed_header_values_are_preserved_in_request_order() {
    let mut headers = HeaderMap::new();
    headers.insert("host", "example.test".parse().unwrap());
    headers.append("x-amz-meta-tag", "first".parse().unwrap());
    headers.append("x-amz-meta-tag", "second".parse().unwrap());
    let request = ReqHead::new(&Method::GET, &"/bucket/object".parse::<Uri>().unwrap(), &headers, "127.0.0.1:1", false);
    assert_eq!(
        signed_headers(&request, &["host", "x-amz-meta-tag"]).unwrap(),
        vec![
            ("host".to_string(), "example.test".to_string()),
            ("x-amz-meta-tag".to_string(), "first".to_string()),
            ("x-amz-meta-tag".to_string(), "second".to_string()),
        ]
    );
}

#[test]
fn the_headers_the_server_loop_keeps_out_of_the_map_are_taken_from_the_head() {
    let mut request = head(&[]);
    request.host = "example.test:9000".to_string();
    request.content_length = 42;
    assert_eq!(header_values(&request, "host").unwrap(), vec!["example.test:9000".to_string()]);
    assert_eq!(header_values(&request, "expect").unwrap(), vec!["100-continue".to_string()]);
    assert_eq!(header_values(&request, "content-length").unwrap(), vec!["42".to_string()]);
    assert_eq!(header_values(&request, "x-amz-meta-absent").err(), Some(ERR_UNSIGNED_HEADERS));
}

/// `YYYYMMDD` and `YYYYMMDDTHHMMSSZ` of now (civil date from the days since the epoch, Hinnant's algorithm).
fn now() -> (String, String) {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 { month_part + 3 } else { month_part - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let date = format!("{year:04}{month:02}{day:02}");
    let stamp = format!("{date}T{:02}{:02}{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60);
    (date, stamp)
}

#[test]
fn a_request_dated_now_passes_the_date_check() {
    let (date, stamp) = now();
    let scope = format!("AKIAEXAMPLE/{date}/us-east-1/s3/aws4_request");
    let credential = CredentialV4::parse(&scope).unwrap();
    assert_eq!(request_date(&head(&[("x-amz-date", &stamp)]), &credential).unwrap().fmt_iso8601().as_str(), stamp);
    assert_eq!(request_date(&head(&[("date", &stamp)]), &credential).unwrap().fmt_iso8601().as_str(), stamp, "Date is used when x-amz-date is absent");
}

#[test]
fn the_date_of_a_request_must_be_there_well_formed_and_the_date_of_the_scope() {
    let credential = CredentialV4::parse("AKIAEXAMPLE/20240102/us-east-1/s3/aws4_request").unwrap();
    assert_eq!(request_date(&head(&[]), &credential).err(), Some(ERR_MISSING_DATE_HEADER));
    assert_eq!(request_date(&head(&[("x-amz-date", "yesterday")]), &credential).err(), Some(ERR_MALFORMED_DATE));
    assert_eq!(request_date(&head(&[("x-amz-date", "20240103T000000Z")]), &credential).err(), Some(ERR_SIGNATURE_DOES_NOT_MATCH));
    assert_eq!(request_date(&head(&[("x-amz-date", "20240102T000000Z")]), &credential).err(), Some(s3lite_types::reloc::api_errors::ERR_REQUEST_TIME_TOO_SKEWED));
    // a time of the day that has the shape but is no time
    assert_eq!(request_date(&head(&[("x-amz-date", "20240102T990000Z")]), &credential).err(), Some(ERR_MALFORMED_DATE));
}

#[test]
fn strict_unit_scope_validation_checks_access_key_region_and_service() {
    let credential = CredentialV4::parse("AKIAIOSFODNN7EXAMPLE/20240102/us-east-1/s3/aws4_request").unwrap();
    assert!(check_scope(&credential, Scope { service: "s3", region: "us-east-1" }).is_ok());
    assert!(check_scope(&credential, Scope { service: "s3", region: "" }).is_ok(), "an unconfigured site region accepts any signed region");
    assert_eq!(check_scope(&credential, Scope { service: "s3", region: "eu-west-1" }).err(), Some(ERR_AUTHORIZATION_HEADER_MALFORMED));
    assert_eq!(check_scope(&credential, Scope { service: "sts", region: "us-east-1" }).err(), Some(ERR_INVALID_SERVICE_STS));

    let other_service = CredentialV4::parse("AKIAIOSFODNN7EXAMPLE/20240102/us-east-1/iam/aws4_request").unwrap();
    assert_eq!(check_scope(&other_service, Scope { service: "s3", region: "us-east-1" }).err(), Some(ERR_INVALID_SERVICE_S3));
    let bad_key = CredentialV4::parse("a/20240102/us-east-1/s3/aws4_request").unwrap();
    assert_eq!(check_scope(&bad_key, Scope { service: "s3", region: "us-east-1" }).err(), Some(ERR_INVALID_ACCESS_KEY_ID));
}

const ROOT_ACCESS_KEY: &str = "unit-root";
const ROOT_SECRET_KEY: &str = "unit-signing-secret";

fn signed_head(method: Method, service: &str, body: &[u8]) -> ReqHead {
    let (date, stamp) = now();
    let amz_date = s3s_sigv4::AmzDate::parse(&stamp).unwrap();
    let hash = hex::encode(Sha256::digest(body));
    let canonical = format!(
        "{method}\n/bucket/object\npartNumber=1&versionId=2\nhost:example.test\nx-amz-date:{stamp}\n\nhost;x-amz-date\n{hash}"
    );
    let string_to_sign = s3s_sigv4::create_string_to_sign(&canonical, &amz_date, "us-east-1", service);
    let signature = s3s_sigv4::calculate_signature(&string_to_sign, ROOT_SECRET_KEY, &amz_date, "us-east-1", service);
    let auth = format!(
        "{ALGORITHM} Credential={ROOT_ACCESS_KEY}/{date}/us-east-1/{service}/aws4_request, SignedHeaders=host;x-amz-date, Signature={signature}"
    );
    request_head(
        &method,
        "/bucket/object?versionId=2&partNumber=1",
        &[("host", "example.test"), ("x-amz-date", &stamp), ("x-amz-content-sha256", &hash), ("authorization", &auth)],
    )
}

fn app_with_root() -> AppState {
    let app = AppState::new();
    {
        let mut root = app.iam.active_cred.write();
        root.access_key = ROOT_ACCESS_KEY.into();
        root.secret_key = ROOT_SECRET_KEY.into();
    }
    app.cells.cfg.api_config.mu.write().root_access = true;
    app
}

#[tokio::test]
async fn the_admin_signature_records_the_verified_root_caller() {
    let app = app_with_root();
    let auth = AuthCtx::of(&app);
    let ctx = set_req_info(&Ctx::background(), ReqInfo::default());
    let request = signed_head(Method::GET, "s3", b"");

    assert_eq!(signed_header_names(&request).unwrap(), ["host", "x-amz-date"]);
    let (cred, owner, code) = validate_admin_signature_with(&auth, &ctx, &request, "us-east-1").await;
    assert_eq!(code, ERR_NONE);
    assert_eq!(cred.access_key, ROOT_ACCESS_KEY);
    assert!(owner);

    let (cred, owner, code) = validate_admin_signature_with(&auth, &ctx, &head(&[]), "us-east-1").await;
    assert_eq!(code, ERR_ACCESS_DENIED);
    assert!(cred.access_key.is_empty());
    assert!(!owner);
    assert_eq!(request_info(&ctx).cred.get().access_key, ROOT_ACCESS_KEY);
    assert!(request_info(&ctx).owner.get());
}

#[tokio::test]
async fn admin_auth_rejects_bad_header_scope_and_missing_signed_fields_before_policy_lookup() {
    let app = app_with_root();
    let auth = AuthCtx::of(&app);
    let ctx = Ctx::background();
    let signed = signed_head(Method::GET, "s3", b"");
    let mut absent_auth = signed.clone();
    absent_auth.headers.remove("authorization");
    let mut absent_date = signed.clone();
    absent_date.headers.remove("x-amz-date");
    let mut mismatched_day = signed.clone();
    mismatched_day.headers.insert("x-amz-date", "20200101T000000Z".parse().unwrap());

    for (request, region, expected) in [
        (&absent_auth, "us-east-1", ERR_ACCESS_DENIED),
        (&signed, "eu-west-1", ERR_AUTHORIZATION_HEADER_MALFORMED),
        (&absent_date, "us-east-1", ERR_UNSIGNED_HEADERS),
        (&mismatched_day, "us-east-1", ERR_SIGNATURE_DOES_NOT_MATCH),
    ] {
        let (cred, code) = check_admin_request_auth_with(&auth, &ctx, request, SERVER_INFO_ADMIN_ACTION, region).await;
        assert_eq!(code, expected);
        assert!(cred.access_key.is_empty());
    }
}

#[tokio::test]
async fn admin_policy_decides_the_verified_callers_action() {
    use crate::auth_handler::auth_head::check_admin_request_auth_using;
    use s3lite_auth::auth;
    use s3lite_policy::domain::policy;
    use s3lite_ports::hubs::iam::RequestAuthorizer;
    use std::sync::Arc;

    struct AdminPolicy(bool);

    #[async_trait::async_trait]
    impl RequestAuthorizer for AdminPolicy {
        async fn is_allowed(&self, args: policy::Args) -> bool {
            assert_eq!(args.account_name, ROOT_ACCESS_KEY);
            assert_eq!(args.action, policy::Action::from(SERVER_INFO_ADMIN_ACTION));
            assert!(args.is_owner);
            assert!(!args.deny_only);
            self.0
        }

        async fn does_policy_allow(&self, _: &str, _: policy::Args) -> bool {
            unreachable!("admin auth checks the verified caller's policy")
        }

        async fn policy_sets_for_explicit_deny(&self, _: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
            unreachable!("admin auth checks the verified caller's policy")
        }

        async fn unread_tag_policy_sets(&self, _: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
            unreachable!("admin auth checks the verified caller's policy")
        }
    }

    let app = app_with_root();
    let auth = AuthCtx::of(&app);
    let ctx = Ctx::background();
    let signed = signed_head(Method::GET, "s3", b"");
    let unsigned = head(&[]);
    for (allowed, expected) in [(true, ERR_NONE), (false, ERR_ACCESS_DENIED)] {
        let iam = Arc::new(AdminPolicy(allowed));
        let (cred, code) = check_admin_request_auth_using(&auth, &ctx, &signed, SERVER_INFO_ADMIN_ACTION, "us-east-1", &iam).await;
        assert_eq!(cred.access_key, ROOT_ACCESS_KEY);
        assert_eq!(code, expected);

        let (cred, code) = check_admin_request_auth_using(&auth, &ctx, &unsigned, SERVER_INFO_ADMIN_ACTION, "us-east-1", &iam).await;
        assert!(cred.access_key.is_empty());
        assert_eq!(code, ERR_ACCESS_DENIED);
    }
}

#[test]
fn sts_accepts_regular_credentials_and_rejects_temporary_and_service_accounts() {
    use crate::auth_handler::auth_head::sts_credential_kind;
    use s3lite_auth::auth;

    let regular = auth::Credentials { access_key: "regular-user".into(), ..Default::default() };
    let temp = auth::Credentials {
        session_token: "local-session".into(),
        expiration: (std::time::UNIX_EPOCH + std::time::Duration::from_secs(2_000_000_000)).into(),
        ..regular.clone()
    };
    let service = auth::Credentials {
        parent_user: "regular-user".into(),
        claims: [(auth::IAM_POLICY_CLAIM_NAME_SA.into(), serde_json::json!("inherited-policy"))].into(),
        ..regular.clone()
    };
    let (cred, code) = sts_credential_kind(regular);
    assert_eq!(code, ERR_NONE);
    assert_eq!(cred.access_key, "regular-user");
    for derived in [temp, service] {
        let (cred, code) = sts_credential_kind(derived);
        assert_eq!(code, ERR_ACCESS_DENIED);
        assert!(cred.access_key.is_empty());
    }
}

#[tokio::test]
async fn sts_checks_the_body_and_propagates_the_account_status() {
    let app = app_with_root();
    let auth = AuthCtx::of(&app);
    let ctx = Ctx::background();
    let body = Bytes::from_static(b"Action=AssumeRole");
    let request = signed_head(Method::POST, "sts", &body);

    let (cred, code) = signed_sts_caller(&auth, &ctx, &request, &body).await;
    assert_eq!(code, ERR_NONE);
    assert_eq!(cred.access_key, ROOT_ACCESS_KEY);

    let (cred, code) = signed_sts_caller(&auth, &ctx, &request, &Bytes::from_static(b"Action=GetCallerIdentity")).await;
    assert_eq!(code, ERR_SIGNATURE_DOES_NOT_MATCH);
    assert!(cred.access_key.is_empty());

    app.cells.cfg.api_config.mu.write().root_access = false;
    let (_, _, code) = verify_header_v4(&auth, &ctx, &request, (Scope { service: "sts", region: "us-east-1" }, Payload::Body(&body))).await;
    assert_eq!(code, ERR_ACCESS_KEY_DISABLED);
}

#[test]
fn header_signature_metadata_excludes_presigned_requests_and_requires_a_supported_payload() {
    use crate::lowered::payload_hash;
    assert!(signed_header_names(&head(&[])).is_none());
    let signed = signed_head(Method::GET, "s3", b"");
    let presigned = ReqHead::new(&Method::GET, &"/bucket/object?X-Amz-Credential=example".parse().unwrap(), &signed.headers, "127.0.0.1:1", false);
    assert!(signed_header_names(&presigned).is_none());
    assert_eq!(payload_hash(&head(&[("x-amz-content-sha256", "STREAMING-AWS4-HMAC-SHA256-PAYLOAD")]), Payload::Declared).err(), Some(ERR_ACCESS_DENIED));
}
