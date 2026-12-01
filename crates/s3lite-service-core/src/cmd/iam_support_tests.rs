use super::*;
use base64::Engine;

fn policy_of(document: &str) -> policy::Policy {
    policy::parse_config(std::io::Cursor::new(document.as_bytes().to_vec())).expect("policy")
}

const READ_ALL: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

#[test]
fn the_policy_of_a_service_account_is_checked_and_sized_before_it_is_kept() {
    assert!(marshal_service_account_policy(None).unwrap().is_none(), "no policy: the account inherits");
    let kept = marshal_service_account_policy(Some(&policy_of(READ_ALL))).unwrap().expect("a policy");
    assert!(String::from_utf8(kept).unwrap().contains("s3:GetObject"));
    let unversioned = policy::Policy { version: String::new(), ..policy_of(READ_ALL) };
    assert!(marshal_service_account_policy(Some(&unversioned)).unwrap().is_some(), "the version is filled in");
    assert!(marshal_service_account_policy(Some(&policy::Policy::default())).unwrap().is_none(), "a blank policy is none");
    let mut broken = policy_of(READ_ALL);
    broken.statements.clear();
    broken.statements.push(policy::Statement::default());
    assert!(marshal_service_account_policy(Some(&broken)).is_err(), "a statement without actions is no policy");

    let resources: Vec<String> = (0..2000).map(|index| format!("\"arn:aws:s3:::bucket-{index}/*\"")).collect();
    let large = format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:GetObject"],"Resource":[{}]}}]}}"#, resources.join(","));
    let error = marshal_service_account_policy(Some(&policy_of(&large))).expect_err("too large");
    assert!(s3lite_errkit::has(&error, &IamError::SessionPolicyTooLarge));
}

fn claims_of(policy_type: Option<&str>, session_policy: Option<&str>) -> jwt::MapClaims {
    let mut claims = jwt::MapClaims::default();
    if let Some(policy_type) = policy_type {
        claims.set(&iam_policy_claim_name_sa(), serde_json::json!(policy_type));
    }
    if let Some(session_policy) = session_policy {
        claims.set(policy::SESSION_POLICY_NAME, serde_json::json!(session_policy));
    }
    claims
}

#[test]
fn a_policy_embedded_in_a_token_is_read_only_when_the_token_says_it_is_embedded() {
    let encoded = base64::engine::general_purpose::STANDARD.encode(READ_ALL);
    assert!(embedded_service_account_policy(&claims_of(None, Some(&encoded))).unwrap().is_none());
    assert!(embedded_service_account_policy(&claims_of(Some(EMBEDDED_POLICY_TYPE), None)).unwrap().is_none());
    assert!(embedded_service_account_policy(&claims_of(Some("inherited-policy"), Some(&encoded))).unwrap().is_none());
    assert!(embedded_service_account_policy(&claims_of(Some(EMBEDDED_POLICY_TYPE), Some(&encoded))).unwrap().is_some());
    assert!(embedded_service_account_policy(&claims_of(Some(EMBEDDED_POLICY_TYPE), Some("%%% not base64"))).is_err());
    assert!(embedded_service_account_policy(&claims_of(Some(EMBEDDED_POLICY_TYPE), Some(&base64::engine::general_purpose::STANDARD.encode("not a policy")))).is_err());
}

#[test]
fn an_export_does_not_turn_a_corrupt_embedded_service_policy_into_inherited_permissions() {
    use crate::internal::auth;
    let state = AppState::new();
    let secret = "service-account-fixture-key";
    let mut claims = serde_json::Map::from_iter([
        (iam_policy_claim_name_sa(), serde_json::json!(EMBEDDED_POLICY_TYPE)),
        (policy::SESSION_POLICY_NAME.to_string(), serde_json::json!(base64::engine::general_purpose::STANDARD.encode(b"{\"Statement\": ["))),
    ]);
    let token = auth::jwt_sign_with_access_key("backup-service", &mut claims, secret);
    let identity = UserIdentity {
        credentials: auth::Credentials {
            access_key: "backup-service".into(),
            parent_user: "archive-reader".into(),
            secret_key: secret.into(),
            session_token: token,
            ..Default::default()
        },
        ..Default::default()
    };

    let error = service_account_snapshot(&AuthCtx::of(&state), identity).err().unwrap();
    assert!(s3lite_errkit::find::<_, policy::Error>(&error).is_some(), "{error}");
}

#[test]
fn a_session_policy_that_is_empty_in_every_field_is_none_for_a_service_account_and_a_refusal_for_a_user() {
    let args_with = |document: &str| policy::Args { claims: std::collections::HashMap::from([(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(document))]), ..Default::default() };
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args_with("{}")), (false, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args_with(r#"{"Id":"archive-only"}"#)), (true, false));
    assert_eq!(is_allowed_by_session_policy(&args_with("{}")), (true, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&policy::Args::default()), (false, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args_with("not json")), (true, false));
    assert!(svc_acct_claims_have_embedded_policy(&serde_json::Map::from_iter([(iam_policy_claim_name_sa(), serde_json::json!(EMBEDDED_POLICY_TYPE))])));
    assert!(!svc_acct_claims_have_embedded_policy(&serde_json::Map::new()));
}

#[test]
fn a_session_policy_limits_both_root_owned_and_self_service_requests() {
    let mut args = policy::Args {
        account_name: "backup-reader".into(),
        bucket_name: "records".into(),
        object_name: "monthly.json".into(),
        action: policy::GET_OBJECT_ACTION,
        is_owner: true,
        deny_only: true,
        claims: std::collections::HashMap::from([(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(READ_ALL))]),
        ..Default::default()
    };
    assert_eq!(is_allowed_by_session_policy(&args), (true, true));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args), (true, true));

    let unversioned = READ_ALL.replace(r#""Version":"2012-10-17","#, "");
    args.claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(unversioned));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args), (true, true));
    args.claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(READ_ALL));

    args.action = policy::PUT_OBJECT_ACTION;
    assert_eq!(is_allowed_by_session_policy(&args), (true, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args), (true, false));

    args.claims.clear();
    assert_eq!(is_allowed_by_session_policy(&args), (false, false));
}

#[test]
fn a_non_string_session_policy_claim_cannot_grant_access() {
    let args = policy::Args {
        claims: std::collections::HashMap::from([(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!({"Version":"2012-10-17"}))]),
        ..Default::default()
    };
    assert_eq!(is_allowed_by_session_policy(&args), (true, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args), (true, false));
}

#[tokio::test]
async fn legacy_password_encrypted_iam_config_is_read_before_trying_kms() {
    use crate::internal::auth;
    use s3lite_ctx::Ctx;
    use std::io::Read;

    let state = AppState::new();
    *state.iam.active_cred.write() = auth::Credentials {
        access_key: "archive-reader".into(),
        secret_key: "startup-test-key".into(),
        ..Default::default()
    };
    let salt = [0xc2; 32];
    let nonce = [0x58; 8];
    // PBKDF2-HMAC-SHA256 with the fixture credential and salt, at the legacy iteration count of 8192.
    let key = hex::decode("2158d6410152c1cddb7e8eb6dd200c1910d4a5074343fe27c521ce14a69960b2").unwrap();
    let plain = br#"{"status":"enabled"}"#;
    let mut ciphertext = [salt.as_slice(), &[2], nonce.as_slice()].concat();
    s3lite_sio::AES_256_GCM.stream(&key).unwrap()
        .encrypt_reader(std::io::Cursor::new(plain), &nonce, None)
        .read_to_end(&mut ciphertext).unwrap();

    let decrypted = decrypt_data_with(&AuthCtx::of(&state), &Ctx::background(), &ciphertext, "config/iam/users/archive-reader/identity.json").await.unwrap();
    assert_eq!(decrypted, plain);
}

#[test]
fn a_replicated_policy_item_keeps_its_name_when_metadata_is_added() {
    let mut policy = IamReplicationItem::default();
    policy.type_ = "policy".into();
    policy.name = "backup-reader".into();
    policy.policy = READ_ALL.as_bytes().to_vec();
    let serialized = serde_json::to_value(&policy).unwrap();
    assert_eq!(serialized["name"], "backup-reader");
    assert_eq!(serialized["policy"]["Version"], "2012-10-17");
}
