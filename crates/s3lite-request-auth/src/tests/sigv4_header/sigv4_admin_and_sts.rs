use super::*;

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
