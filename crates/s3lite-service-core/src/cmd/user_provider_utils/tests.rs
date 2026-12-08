//! Which provider an access key belongs to, and what the claims of a session say about its user.
use super::*;
use crate::cmd::iam_directory_tests::TestDirectory;
use crate::internal::auth::{Credentials, IAM_POLICY_CLAIM_NAME_SA};
use std::sync::Arc;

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

#[tokio::test]
async fn a_builtin_identity_without_validation_needs_no_store_and_other_providers_must_be_supported() {
    let app = AppState::new();
    let state = AuthCtx::of(&app);
    let ctx = Ctx::background();
    let user = get_user_with_provider_with(&state, &ctx, admin_types::BUILTIN_PROVIDER, "backup-reader", false).await.unwrap();
    assert_eq!(user, "backup-reader");
    let error = get_user_with_provider_with(&state, &ctx, "unknown", "backup-reader", false).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
}

#[test]
fn ldap_credential_reports_use_the_username_from_the_session_claim() {
    let app = AppState::new();
    let state = AuthCtx::of(&app);
    let mut response = admin_types::InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&state, &claims(&[(LDAP_USER, DN)]), admin_types::LDAP_PROVIDER, &mut response);
    assert_eq!(response.user_provider, admin_types::LDAP_PROVIDER);
    assert_eq!(response.ldap_specific_info.username, DN);
}

#[test]
fn builtin_credential_reports_have_no_directory_specific_identity() {
    let app = AppState::new();
    let mut response = admin_types::InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&AuthCtx::of(&app), &HashMap::new(), admin_types::BUILTIN_PROVIDER, &mut response);
    assert_eq!(response.user_provider, admin_types::BUILTIN_PROVIDER);
    assert!(response.ldap_specific_info.username.is_empty());
    assert!(response.open_id_specific_info.config_name.is_empty());
}

#[tokio::test]
async fn user_validation_checks_the_builtin_directory_and_refuses_an_unconfigured_provider() {
    let app = AppState::new();
    let reader = Credentials {
        access_key: "backup-reader".into(),
        secret_key: "backup-reader-secret".into(),
        ..Default::default()
    };
    app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory {
        initialized: true,
        users_sys_type: SRV_USERS_SYS_TYPE.get().into(),
        users: HashMap::from([(
            reader.access_key.clone(),
            UserIdentity { credentials: reader, ..Default::default() },
        )]),
        ..Default::default()
    })));
    let auth = AuthCtx::of(&app);
    let ctx = Ctx::background();
    let found = get_user_with_provider_with(&auth, &ctx, admin_types::BUILTIN_PROVIDER, "backup-reader", true).await.unwrap();
    assert_eq!(found, "backup-reader");
    let error = get_user_with_provider_with(&auth, &ctx, admin_types::BUILTIN_PROVIDER, "retired-reader", true).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    let error = get_user_with_provider_with(&auth, &ctx, admin_types::LDAP_PROVIDER, DN, true).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed));
}

#[tokio::test]
async fn ldap_user_validation_uses_the_directory_dn_and_allows_cleanup_by_an_exact_dn() {
    use s3lite_ldap::pkg::{go_ldap, ldap::DNSearchResult};

    let directory = Arc::new(TestDirectory {
        initialized: true,
        users_sys_type: LDAP_USERS_SYS_TYPE.into(),
        ..Default::default()
    });
    directory.ldap.write().ldap.enabled = true;
    let mut app = AppState::new();
    app.iam.iam_sys.svc_set(Some(directory));
    app.iam.lookup_ldap_user_dn = |config, username| {
        assert!(config.enabled());
        if username == "alice" {
            let actual_dn = "UID=alice,OU=people,DC=example,DC=org";
            return Ok(Some(DNSearchResult {
                actual_dn: actual_dn.into(),
                norm_dn: DN.into(),
                parsed: go_ldap::parse_dn(actual_dn).unwrap(),
                ..Default::default()
            }));
        }
        Ok(None)
    };

    let auth = AuthCtx::of(&app);
    let ctx = Ctx::background();
    let removed_dn = "UID=old-backup,OU=people,DC=example,DC=org";
    let lookup = |user, validate| get_user_with_provider_with(&auth, &ctx, admin_types::LDAP_PROVIDER, user, validate);
    assert_eq!(lookup("alice", true).await.unwrap(), DN);
    assert_eq!(lookup(removed_dn, false).await.unwrap(), removed_dn);
    for (name, validate) in [(removed_dn, true), ("old-backup", false)] {
        let error = lookup(name, validate).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
    }
}

#[test]
fn a_named_openid_provider_reports_the_identity_claims_selected_by_its_role() {
    use crate::internal::config::{self, identity::openid};
    use s3lite_kernel::domain::kernel::arn::new_iam_role_arn;

    let target = "staff";
    let role = new_iam_role_arn("staff-identity", "us-east-1").unwrap();
    let provider = openid::ProviderCfg {
        role_policy: "readonly".into(),
        role_arn: role.clone(),
        user_readable_claim: "preferred_username".into(),
        user_id_claim: "sub".into(),
        ..Default::default()
    };
    let provider = Arc::new(provider);
    let identity = Arc::new(TestDirectory::default());
    *identity.open_id.write() = openid::Config {
        enabled: true,
        arn_provider_cfgs_map: HashMap::from([(role.clone(), provider.clone())]),
        provider_cfgs: HashMap::from([(target.into(), provider)]),
        role_arn_policy_map: HashMap::from([(role.clone(), "readonly".into())]),
        ..Default::default()
    };

    let subsystem = config::IDENTITY_OPEN_ID_SUB_SYS;
    let defaults = (*openid::DEFAULT_KVS).clone();
    config::register_default_kvs(HashMap::from([(subsystem.into(), defaults.clone())]));
    let app = AppState::new();
    app.iam.iam_sys.svc_set(Some(identity));
    app.cells.cfg.server_config.set(Some(config::Config(HashMap::from([(
        subsystem.into(),
        HashMap::from([(target.into(), defaults)]),
    )]))));

    let auth = AuthCtx::of(&app);
    let role_name = role.string();
    let session = claims(&[(ROLE_ARN_CLAIM, &role_name), ("preferred_username", "alice"), ("sub", "staff-71")]);
    let mut response = admin_types::InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&auth, &session, admin_types::OPEN_ID_PROVIDER, &mut response);
    assert_eq!(response.user_provider, admin_types::OPEN_ID_PROVIDER);
    let info = response.open_id_specific_info;
    assert_eq!((info.config_name.as_str(), info.display_name.as_str(), info.user_id.as_str()), (target, "alice", "staff-71"));

    let missing_role = get_open_id_info_from_claims_with(&auth, &claims(&[("sub", "staff-71")]));
    assert!(missing_role.config_name.is_empty());
    assert!(missing_role.user_id.is_empty());
}
