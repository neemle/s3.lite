//! Which provider an access key belongs to, and what the claims of a session say about its user.
use super::*;
use crate::internal::auth::{Credentials, IAM_POLICY_CLAIM_NAME_SA};

const DN: &str = "uid=alice,ou=people,dc=example,dc=org";

fn claims(pairs: &[(&str, &str)]) -> HashMap<String, serde_json::Value> {
    pairs.iter().map(|(key, value)| (key.to_string(), serde_json::json!(value))).collect()
}

fn service_account(parent: &str, pairs: &[(&str, &str)]) -> Credentials {
    let mut credentials = Credentials { access_key: "sa-key".to_string(), parent_user: parent.to_string(), claims: claims(pairs), ..Default::default() };
    credentials.claims.insert(IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::json!("inherited-policy"));
    credentials
}

#[test]
fn a_regular_user_is_always_a_builtin_user() {
    let regular = Credentials { access_key: "alice".to_string(), claims: claims(&[(LDAP_USER, DN)]), ..Default::default() };
    assert_eq!(guess_user_provider(&regular), admin_types::BUILTIN_PROVIDER);
}

#[test]
fn a_temporary_user_follows_the_claims_of_its_session_like_a_service_account() {
    let temporary = Credentials {
        access_key: "temporary".to_string(),
        session_token: "token".to_string(),
        expiration: s3lite_time::Timestamp::now() + std::time::Duration::from_secs(60),
        claims: claims(&[(LDAP_USER, DN)]),
        ..Default::default()
    };
    assert_eq!(guess_user_provider(&temporary), admin_types::LDAP_PROVIDER);
}

#[test]
fn a_service_account_follows_the_claims_of_its_session() {
    assert_eq!(guess_user_provider(&service_account("alice", &[(LDAP_USER, DN)])), admin_types::LDAP_PROVIDER);
    assert_eq!(guess_user_provider(&service_account("custom:alice", &[(SUB_CLAIM, "alice")])), "custom", "the prefix of the parent names the provider");
    assert_eq!(guess_user_provider(&service_account("hashedid", &[(SUB_CLAIM, "alice")])), admin_types::OPEN_ID_PROVIDER);
    assert_eq!(guess_user_provider(&service_account("alice", &[])), admin_types::BUILTIN_PROVIDER);
}

#[test]
fn an_ldap_user_is_the_directory_name_or_the_given_dn() {
    assert_eq!(accepted_ldap_user(Some("uid=alice,dc=norm".to_string()), DN, true, true).unwrap(), "uid=alice,dc=norm");
    assert_eq!(accepted_ldap_user(None, DN, false, true).unwrap(), DN, "an unvalidated DN the directory does not know is taken as it is");
    for (validate, parses_as_dn) in [(true, true), (false, false), (true, false)] {
        let error = accepted_ldap_user(None, "alice", validate, parses_as_dn).unwrap_err();
        assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser), "validate={validate} dn={parses_as_dn}");
    }
}

#[test]
fn the_ldap_username_is_taken_from_the_claims() {
    assert_eq!(get_ldap_info_from_claims(&claims(&[(LDAP_USER, DN)])).username, DN);
    assert_eq!(get_ldap_info_from_claims(&claims(&[])).username, "");
}

fn role(name: &str, arn: &str) -> admin_types::IDPListItem {
    admin_types::IDPListItem { name: name.to_string(), role_arn: arn.to_string(), ..Default::default() }
}

#[test]
fn the_role_of_a_session_names_its_openid_configuration() {
    let configs = [role("first", "arn:one"), role("second", "arn:two")];
    assert_eq!(config_name_of_role(&configs, Some(&serde_json::json!("arn:two"))), Some("second".to_string()));
    assert_eq!(config_name_of_role(&configs, Some(&serde_json::json!("arn:other"))), None);
    assert_eq!(config_name_of_role(&configs, Some(&serde_json::json!(7))), None, "a role that is no text");
    assert_eq!(config_name_of_role(&configs, None), None);
}

#[test]
fn the_openid_info_reports_only_the_claims_the_configuration_names() {
    let session = claims(&[("name", "Alice A."), ("sub", "u-1")]);
    let full = open_id_info("provider", ("name", "sub"), &session);
    assert_eq!((full.config_name.as_str(), full.display_name.as_str(), full.display_name_claim.as_str()), ("provider", "Alice A.", "name"));
    assert_eq!((full.user_id.as_str(), full.user_id_claim.as_str()), ("u-1", "sub"));
    let none = open_id_info("provider", ("", ""), &session);
    assert_eq!((none.display_name_claim.as_str(), none.user_id_claim.as_str(), none.display_name.as_str()), ("", "", ""));
    let missing = open_id_info("provider", ("nickname", ""), &session);
    assert_eq!((missing.display_name.as_str(), missing.display_name_claim.as_str()), ("", "nickname"));
}
