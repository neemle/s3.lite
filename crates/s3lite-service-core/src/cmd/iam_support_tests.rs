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
fn a_session_policy_that_is_empty_in_every_field_is_none_for_a_service_account_and_a_refusal_for_a_user() {
    let args_with = |document: &str| policy::Args { claims: std::collections::HashMap::from([(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(document))]), ..Default::default() };
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args_with("{}")), (false, false));
    assert_eq!(is_allowed_by_session_policy(&args_with("{}")), (true, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&policy::Args::default()), (false, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args_with("not json")), (true, false));
    assert!(svc_acct_claims_have_embedded_policy(&serde_json::Map::from_iter([(iam_policy_claim_name_sa(), serde_json::json!(EMBEDDED_POLICY_TYPE))])));
    assert!(!svc_acct_claims_have_embedded_policy(&serde_json::Map::new()));
}
