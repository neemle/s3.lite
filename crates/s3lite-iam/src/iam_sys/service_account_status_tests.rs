use super::service_account::{add_snapshot_claims, new_service_account_credentials, parent_claim_matches, service_account_policy_claims, validate_new_service_account};
use super::claims::Claims;
use crate::admin_types;
use crate::internal::auth;
use crate::pkg::policy;
use crate::{INHERITED_POLICY_TYPE, PARENT_CLAIM, iam_policy_claim_name_sa};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, json};
use s3lite_types::domain::types::typed_errors::{IamError, RequestError};
use s3lite_types::reloc::iam::NewServiceAccountOpts;

#[test]
fn each_accepted_account_status_becomes_the_stored_enabled_or_disabled_flag() {
    let enabled = admin_types::ACCOUNT_ENABLED.to_string();
    let disabled = admin_types::ACCOUNT_DISABLED.to_string();
    for (requested, expected) in [
        (String::new(), auth::ACCOUNT_ON),
        (auth::ACCOUNT_ON.to_string(), auth::ACCOUNT_ON),
        (enabled, auth::ACCOUNT_ON),
        (auth::ACCOUNT_OFF.to_string(), auth::ACCOUNT_OFF),
        (disabled, auth::ACCOUNT_OFF),
    ] {
        let options = NewServiceAccountOpts {
            access_key: "report-service".into(),
            secret_key: "report-service-secret".into(),
            status: requested.clone(),
            name: "Reports reader".into(),
            description: "reads the nightly reports".into(),
            ..Default::default()
        };
        let mut claims = Claims::new();
        let cred = new_service_account_credentials("report-reader", vec!["auditors".to_owned()], &options, &mut claims).unwrap();

        assert_eq!(cred.status, expected, "the requested status {requested:?} must store {expected:?}");
        assert_eq!(cred.parent_user, "report-reader");
        assert_eq!(cred.groups, &["auditors".to_owned()]);
        assert_eq!(cred.name, "Reports reader");
        assert_eq!(cred.description, "reads the nightly reports");
    }

    let bogus = NewServiceAccountOpts { status: "maybe".into(), ..Default::default() };
    let mut claims = Claims::new();
    let error = new_service_account_credentials("report-reader", Vec::new(), &bogus, &mut claims).unwrap_err();
    assert_eq!(error.downcast_ref::<RequestError>(), Some(&RequestError::InvalidArgument), "an unknown status is refused, not defaulted");
}

#[test]
fn a_generated_key_pair_never_repeats_the_parent_account() {
    let options = NewServiceAccountOpts { name: "Nightly".into(), ..Default::default() };
    let mut claims = Claims::new();
    let cred = new_service_account_credentials("report-reader", Vec::new(), &options, &mut claims).unwrap();

    assert!(!cred.access_key.is_empty() && !cred.secret_key.is_empty());
    assert_ne!(cred.access_key, "report-reader", "a service account is never its own parent");
    assert_eq!(cred.status, auth::ACCOUNT_ON, "no status named means enabled");
}

#[test]
fn a_blank_or_absent_policy_claim_inherits_the_parent_rather_than_embedding_nothing() {
    let blank = NewServiceAccountOpts {
        preserve_empty_embedded_policy: true,
        claims: Map::from_iter([(policy::SESSION_POLICY_NAME.into(), json!(""))]),
        ..Default::default()
    };
    let claims = service_account_policy_claims("report-reader", &blank, &[]);
    assert!(!claims.contains_key(policy::SESSION_POLICY_NAME), "an empty claim embeds no policy document");
    assert_eq!(claims[&iam_policy_claim_name_sa()], INHERITED_POLICY_TYPE);

    let absent = NewServiceAccountOpts { preserve_empty_embedded_policy: true, ..Default::default() };
    let claims = service_account_policy_claims("report-reader", &absent, &[]);
    assert!(!claims.contains_key(policy::SESSION_POLICY_NAME));
    assert_eq!(claims[&iam_policy_claim_name_sa()], INHERITED_POLICY_TYPE, "nothing to preserve still inherits");
}

#[test]
fn a_snapshot_policy_claim_is_kept_only_when_no_explicit_policy_owns_it() {
    let encoded = STANDARD.encode(b"{}");
    let options = NewServiceAccountOpts {
        session_policy: None,
        claims: Map::from_iter([
            (policy::SESSION_POLICY_NAME.into(), json!(encoded.clone())),
            ("team".into(), json!("reports")),
        ]),
        ..Default::default()
    };

    let mut claims = Claims::new();
    claims.insert(PARENT_CLAIM.to_owned(), json!("report-reader"));
    add_snapshot_claims(&mut claims, &options);
    assert_eq!(claims[policy::SESSION_POLICY_NAME], encoded, "with no explicit policy the snapshot claim owns the account policy");
    assert_eq!(claims["team"], "reports");

    let mut kept = Claims::new();
    kept.insert("team".to_owned(), json!("nightly"));
    add_snapshot_claims(&mut kept, &options);
    assert_eq!(kept["team"], "nightly", "a claim the account already has is never overwritten");
}

#[test]
fn a_service_account_request_is_allowed_only_for_the_parent_the_backend_detected() {
    let without_parent = policy::Args { claims: Map::from_iter([("team".into(), json!("reports"))]).into_iter().collect(), ..Default::default() };
    assert!(!parent_claim_matches(&without_parent, "report-reader"), "a session token naming no parent may not borrow one");

    let mut claims = without_parent.claims.clone();
    claims.insert(PARENT_CLAIM.into(), json!("report-reader"));
    let named = policy::Args { claims, ..Default::default() };
    assert!(parent_claim_matches(&named, "report-reader"));
    assert!(!parent_claim_matches(&named, "another-parent"), "the claim must name the parent found in the backend");
}

#[test]
fn a_preserved_empty_snapshot_policy_gets_a_version_only_when_it_has_none() {
    let versionless = policy::Policy::unmarshal_json(br#"{"Statement":[{"Effect":"Deny","Action":"s3:*","Resource":"*"}]}"#).unwrap();
    let options = NewServiceAccountOpts { preserve_empty_embedded_policy: true, session_policy: Some(versionless), ..Default::default() };
    let claims = service_account_policy_claims("report-reader", &options, &[]);
    let embedded: policy::Policy = serde_json::from_slice(&STANDARD.decode(claims[policy::SESSION_POLICY_NAME].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(embedded.version, policy::DEFAULT_VERSION, "a snapshot policy without a version is stored with the default one");
    assert_eq!(embedded.statements.len(), 1, "the deny-all statement itself is preserved");

    let versioned = policy::Policy::unmarshal_json(br#"{"Version":"2008-10-17","Statement":[{"Effect":"Deny","Action":"s3:*","Resource":"*"}]}"#).unwrap();
    let options = NewServiceAccountOpts { preserve_empty_embedded_policy: true, session_policy: Some(versioned), ..Default::default() };
    let claims = service_account_policy_claims("report-reader", &options, &[]);
    let embedded: policy::Policy = serde_json::from_slice(&STANDARD.decode(claims[policy::SESSION_POLICY_NAME].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(embedded.version, "2008-10-17", "a version the snapshot already carries is never rewritten");
}

#[test]
fn a_session_policy_over_the_embedded_limit_is_refused_rather_than_stored_truncated() {
    let resources: Vec<String> = (0..2000).map(|index| format!("\"arn:aws:s3:::bucket-{index}/*\"")).collect();
    let document = format!(
        r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:GetObject"],"Resource":[{}]}}]}}"#,
        resources.join(","),
    );
    let options = NewServiceAccountOpts {
        access_key: "report-service".into(),
        secret_key: "unit-report-service-key".into(),
        session_policy: Some(policy::Policy::unmarshal_json(document.as_bytes()).unwrap()),
        ..Default::default()
    };
    let error = validate_new_service_account("report-reader", &options).unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::SessionPolicyTooLarge), "an oversized policy is refused: {error:#}");
}

#[test]
fn a_secret_key_shorter_than_the_credential_rules_rejects_the_new_service_account() {
    let options = NewServiceAccountOpts {
        access_key: "report-service".into(),
        secret_key: "short".into(),
        ..Default::default()
    };
    let mut claims = Claims::new();
    let error = new_service_account_credentials("report-reader", Vec::new(), &options, &mut claims).unwrap_err();
    assert!(error.to_string().contains("secret key length"), "the pair is built by the credential rules, which set their own bound: {error}");
}
