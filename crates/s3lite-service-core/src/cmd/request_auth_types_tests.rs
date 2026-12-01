use super::*;
use crate::cmd::iam_directory_tests::TestDirectory;
use std::sync::Arc;
use std::time::Duration;
use s3lite_types::reloc::api_errors::ERR_INTERNAL_ERROR;

fn app() -> &'static crate::cmd::AppState {
    Box::leak(Box::new(crate::cmd::AppState::new()))
}

fn static_user(access_key: &str) -> auth::Credentials {
    auth::Credentials { access_key: access_key.into(), secret_key: "secret-key-1234".into(), ..Default::default() }
}

fn temporary(token: &str, lifetime: Option<Duration>) -> auth::Credentials {
    let expiration = match lifetime {
        Some(lifetime) => s3lite_time::Timestamp::now() + lifetime,
        None => s3lite_time::Timestamp::from_unix(1_000_000, 0).unwrap(),
    };
    auth::Credentials { access_key: "temporary".into(), session_token: token.into(), expiration, parent_user: "parent".into(), ..Default::default() }
}

#[test]
fn a_region_is_the_one_of_the_site_when_the_site_has_none_or_both_mean_the_default() {
    assert!(region_matches("eu-west-1", ""), "a site without a region takes any");
    assert!(region_matches("US", "US"));
    assert!(region_matches("", "US"), "the old clients that sign for US mean the default region");
    assert!(!region_matches("US", "eu-west-1"));
    assert!(!region_matches("eu-west-1", "eu-east-1"));
}

#[test]
fn the_token_of_a_request_breaks_the_rule_of_its_account_in_one_of_four_ways() {
    // a token without an access key
    assert_eq!(token_rule_broken("t", &auth::Credentials::default()), Some(ERR_NO_ACCESS_KEY));
    // a temporary account without its token, a static account with one, a temporary account with another account's
    assert_eq!(token_rule_broken("", &temporary("t", Some(Duration::from_secs(60)))), Some(ERR_INVALID_TOKEN));
    assert_eq!(token_rule_broken("t", &static_user("alice")), Some(ERR_INVALID_TOKEN));
    assert_eq!(token_rule_broken("other", &temporary("t", Some(Duration::from_secs(60)))), Some(ERR_INVALID_TOKEN));
    // none broken
    assert_eq!(token_rule_broken("t", &temporary("t", Some(Duration::from_secs(60)))), None);
    assert_eq!(token_rule_broken("", &static_user("alice")), None);
}

#[tokio::test]
async fn an_account_is_the_root_account_or_one_the_iam_knows_and_a_node_without_iam_is_not_ready() {
    let state = app();
    *state.iam.active_cred.write() = static_user("root-key");
    let auth = AuthCtx::of(state);
    assert_eq!(account(&auth, &Ctx::background(), "root-key").await.unwrap().access_key, "root-key");
    assert_eq!(account(&auth, &Ctx::background(), "alice").await.err(), Some(ERR_IAM_NOT_INITIALIZED));
}

#[tokio::test]
async fn account_lookup_distinguishes_disabled_unknown_and_unavailable_iam_records() {
    use s3lite_types::reloc::iam::UserIdentity;

    let state = app();
    let auth = AuthCtx::of(state);
    let ctx = Ctx::background();
    state.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory::default())));
    assert_eq!(account(&auth, &ctx, "backup-reader").await.err(), Some(ERR_IAM_NOT_INITIALIZED));

    let enabled = static_user("backup-reader");
    let disabled = auth::Credentials { status: auth::ACCOUNT_OFF.into(), ..static_user("former-reader") };
    state.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory {
        initialized: true,
        users: HashMap::from([
            (enabled.access_key.clone(), UserIdentity { credentials: enabled.clone(), ..Default::default() }),
            (disabled.access_key.clone(), UserIdentity { credentials: disabled, ..Default::default() }),
        ]),
        ..Default::default()
    })));
    assert_eq!(account(&auth, &ctx, "backup-reader").await.unwrap().secret_key, enabled.secret_key);
    assert_eq!(account(&auth, &ctx, "former-reader").await.err(), Some(ERR_ACCESS_KEY_DISABLED));
    assert_eq!(account(&auth, &ctx, "missing-reader").await.err(), Some(ERR_INVALID_ACCESS_KEY_ID));

    state.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory {
        initialized: true,
        lookup_unavailable: true,
        ..Default::default()
    })));
    assert_eq!(account(&auth, &ctx, "backup-reader").await.err(), Some(ERR_IAM_NOT_INITIALIZED));
}

#[test]
fn the_peer_token_supplier_observes_a_new_token_after_credential_rotation() {
    let state = app();
    *state.iam.node_auth_token.write() = "node-token-before-rotation".into();
    let token = new_cached_auth_token(&state.iam);
    assert_eq!(token(), "node-token-before-rotation");
    *state.iam.node_auth_token.write() = "node-token-after-rotation".into();
    assert_eq!(token(), "node-token-after-rotation");
}

#[test]
fn a_metrics_token_needs_the_configured_issuer() {
    let issuer = "https://login.example.test/staff";
    let mut claims = serde_json::Map::new();
    assert!(!issuer_is(&claims, issuer));
    claims.insert("iss".into(), serde_json::json!(""));
    assert!(!issuer_is(&claims, issuer));
    claims.insert("iss".into(), serde_json::json!(issuer));
    assert!(issuer_is(&claims, issuer));
    assert!(!issuer_is(&claims, "https://login.example.test/contractors"));
}

#[test]
fn an_installed_authorization_plugin_receives_the_original_session_policy_claim() {
    use crate::internal::config::policy::plugin;
    use base64::engine::general_purpose::STANDARD;

    let state = app();
    let root = static_user("root-key");
    *state.iam.active_cred.write() = root.clone();
    let auth = AuthCtx::of(state);
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::records/*"}]}"#;
    let encoded = STANDARD.encode(document.as_bytes());
    let mut claims = serde_json::Map::from_iter([(policy::SESSION_POLICY_NAME.into(), serde_json::json!(encoded))]);
    let token = auth::jwt_sign_with_access_key("backup-session", &mut claims, &root.secret_key);

    let decoded = get_claims_from_token_with_secret_with(&auth, &token, &root.secret_key).unwrap();
    assert_eq!(decoded.lookup(&SESSION_POLICY_NAME_EXTRACTED), (document.into(), true));

    let plugin = plugin::new(plugin::Args {
        url: Some(s3lite_kernel::domain::kernel::net::parse_httpurl("https://policy.example.test/authorize").unwrap()),
        ..Default::default()
    }).unwrap();
    let plugin = Arc::new(plugin);
    state.iam.set_authz_plugin(Some(plugin.clone()));
    assert!(Arc::ptr_eq(&state.iam.authz_plugin().unwrap(), &plugin));
    let forwarded = get_claims_from_token_with_secret_with(&auth, &token, &root.secret_key).unwrap();
    assert_eq!(forwarded.lookup(policy::SESSION_POLICY_NAME), (encoded, true));
    assert!(!forwarded.lookup(&SESSION_POLICY_NAME_EXTRACTED).1);

    state.iam.set_authz_plugin(None);
    let decoded = get_claims_from_token_with_secret_with(&auth, &token, &root.secret_key).unwrap();
    assert!(decoded.lookup(&SESSION_POLICY_NAME_EXTRACTED).1);
}

#[test]
fn the_root_signed_session_token_can_be_read_after_the_service_signing_key_changes() {
    let state = app();
    let root = static_user("root-key");
    *state.iam.active_cred.write() = root.clone();
    let auth = AuthCtx::of(state);
    let mut claims = serde_json::Map::from_iter([("role".into(), serde_json::json!("backup-reader"))]);
    let token = auth::jwt_sign_with_access_key("backup-session", &mut claims, &root.secret_key);
    let decoded = get_claims_from_token_with_secret_with(&auth, &token, "replacement-service-key").unwrap();
    assert_eq!(decoded.lookup("role"), ("backup-reader".into(), true));
}

#[test]
fn a_session_token_with_a_malformed_policy_is_rejected_even_when_it_is_signed() {
    let state = app();
    let root = static_user("root-key");
    *state.iam.active_cred.write() = root.clone();
    let auth = AuthCtx::of(state);
    let mut claims = serde_json::Map::from_iter([
        (policy::SESSION_POLICY_NAME.into(), serde_json::json!("<not a base64 policy>")),
    ]);
    let token = auth::jwt_sign_with_access_key("backup-session", &mut claims, &root.secret_key);
    let error = get_claims_from_token_with_secret_with(&auth, &token, &root.secret_key).err().unwrap();
    assert!(s3lite_errkit::has(&error, &AuthTokenError::Authentication));
}

#[tokio::test(start_paused = true)]
async fn reloading_the_identity_plugin_replaces_the_handle_and_can_clear_it() {
    use crate::internal::config::identity::plugin;

    let app = crate::cmd::AppState::new();
    let stop = tokio_util::sync::CancellationToken::new();
    let role = s3lite_kernel::domain::kernel::arn::new_iam_role_arn("backup-identities", "us-east-1").unwrap();
    let settings = plugin::Args {
        url: Some(s3lite_kernel::domain::kernel::net::parse_httpurl("https://identity.example.test/authenticate").unwrap()),
        role_policy: "readonly".into(),
        role_arn: role.clone(),
        ..Default::default()
    };
    let first = plugin::new(stop.clone(), settings.clone()).unwrap();
    let replacement = plugin::new(stop.clone(), plugin::Args { role_policy: "readwrite".into(), ..settings }).unwrap();

    assert!(app.iam.authn_plugin().is_none());
    app.iam.set_authn_plugin(Some(first));
    assert_eq!(app.iam.authn_plugin().unwrap().get_role_info()[&role], "readonly");
    app.iam.set_authn_plugin(Some(replacement));
    assert_eq!(app.iam.authn_plugin().unwrap().get_role_info()[&role], "readwrite");
    app.iam.set_authn_plugin(None);
    assert!(app.iam.authn_plugin().is_none());
    stop.cancel();
}

#[tokio::test]
async fn a_key_is_valid_with_the_token_its_account_needs_and_an_expired_account_is_refused() {
    let state = app();
    *state.iam.active_cred.write() = static_user("root-key");
    let auth = AuthCtx::of(state);
    let ctx = Ctx::background();

    let (root, owner, code) = check_key_valid(&auth, &ctx, "", "root-key").await;
    assert_eq!((root.access_key.as_str(), owner, code), ("root-key", true, ERR_NONE));
    let (_, owner, code) = check_key_valid(&auth, &ctx, "", "unknown").await;
    assert_eq!((owner, code), (false, ERR_IAM_NOT_INITIALIZED));
    let (_, owner, code) = check_key_valid(&auth, &ctx, "token", "root-key").await;
    assert_eq!((owner, code), (false, ERR_INVALID_TOKEN), "root has no token");

    let (claims, code) = check_claims_from_token(&auth, &ctx, "", &static_user("alice"));
    assert_eq!((claims.map(|claims| claims.len()), code), (Some(0), ERR_NONE));
    let (claims, code) = check_claims_from_token(&auth, &ctx, "t", &temporary("t", None));
    assert!(claims.is_none() && code != ERR_NONE, "the credentials expired");
    let (claims, code) = check_claims_from_token(&auth, &ctx, "t", &temporary("t", Some(Duration::from_secs(60))));
    assert!(claims.is_none() && code != ERR_NONE, "a token that is no token");
}

#[test]
fn the_owner_is_the_root_account_and_its_accounts_unless_a_session_policy_narrows_it() {
    let state = app();
    *state.iam.active_cred.write() = static_user("root-key");
    let auth = AuthCtx::of(state);
    let child = auth::Credentials { parent_user: "root-key".into(), ..static_user("child") };
    let replicator = auth::Credentials { parent_user: "root-key".into(), ..static_user(SITE_REPLICATOR_SVC_ACC) };
    assert_eq!(owner_of(&auth, &static_user("root-key"), None), Ok(true));
    assert_eq!(owner_of(&auth, &child, None), Ok(true));
    assert_eq!(owner_of(&auth, &replicator, None), Ok(false), "the replicator is no owner");
    assert_eq!(owner_of(&auth, &static_user("alice"), None), Ok(false));
    let narrowed = HashMap::from([(policy::SESSION_POLICY_NAME.to_string(), serde_json::json!("policy"))]);
    assert_eq!(owner_of(&auth, &child, Some(&narrowed)), Ok(false));
}

#[tokio::test]
async fn the_root_account_is_refused_where_the_root_access_is_turned_off() {
    let state = app();
    *state.iam.active_cred.write() = static_user("root-key");
    state.cells.cfg.api_config.mu.write().root_access = false;
    let auth = AuthCtx::of(state);
    assert_eq!(owner_of(&auth, &static_user("root-key"), None).err(), Some(ERR_ACCESS_KEY_DISABLED));
    let child = auth::Credentials { access_key: "child".into(), parent_user: "root-key".into(), ..Default::default() };
    assert_eq!(owner_of(&auth, &child, None).err(), Some(ERR_ACCESS_KEY_DISABLED), "an account of the root account is owned by it");
    assert_eq!(owner_of(&auth, &static_user("alice"), None).ok(), Some(false));
    let (_, owner, code) = check_key_valid(&auth, &Ctx::background(), "", "root-key").await;
    assert_eq!((owner, code), (false, ERR_ACCESS_KEY_DISABLED));
}

fn service_account(secret: &str) -> auth::Credentials {
    let mut claims = serde_json::Map::new();
    claims.insert(auth::IAM_POLICY_CLAIM_NAME_SA.to_string(), serde_json::json!("inherited-policy"));
    let session_token = auth::jwt_sign_with_access_key("svc", &mut claims.clone(), secret);
    auth::Credentials { access_key: "svc".into(), secret_key: secret.into(), session_token, parent_user: "parent".into(), claims: claims.into_iter().collect(), ..Default::default() }
}

#[test]
fn the_claims_of_a_service_account_are_the_ones_of_its_own_token_signed_with_its_own_key() {
    let state = app();
    *state.iam.active_cred.write() = static_user("root-key");
    let auth = AuthCtx::of(state);
    let account = service_account("service-secret-1");
    let ctx = Ctx::background();

    let (claims, code) = claims_from_token_with(&auth, &ctx, "", &account, &mut || Ok("service-secret-1".to_string()));
    assert_eq!(code, ERR_NONE);
    assert_eq!(claims.unwrap()["accessKey"], serde_json::json!("svc"));
    let (claims, code) = claims_from_token_with(&auth, &ctx, "", &account, &mut || Ok("another-secret-2".to_string()));
    assert!(claims.is_none() && code != ERR_NONE, "a token signed with another key is no token of the account");
}

#[test]
fn an_account_whose_key_cannot_be_had_is_answered_with_the_error_of_that_and_only_when_its_token_passed_the_rules() {
    let state = app();
    let auth = AuthCtx::of(state);
    let ctx = Ctx::background();
    let lost = || -> Result<String> { Err(anyhow::anyhow!("the signing key of the site replication cannot be read")) };

    let (claims, code) = claims_from_token_with(&auth, &ctx, "", &static_user("alice"), &mut || lost());
    assert!(claims.is_none() && code == ERR_INTERNAL_ERROR, "{code:?}");
    // the rules of the token come first: the key is not asked for
    let mut asked = false;
    let (_, code) = claims_from_token_with(&auth, &ctx, "t", &static_user("alice"), &mut || { asked = true; lost() });
    assert!(code == ERR_INVALID_TOKEN && !asked);
}

#[test]
fn the_key_that_signed_the_token_of_an_account_is_the_root_key_the_signing_key_of_the_site_replication_or_its_own() {
    let root = static_user("root-key");
    let signing = || Ok::<_, anyhow::Error>("signing-key-3".to_string());
    let alice = auth::Credentials { parent_user: "someone".into(), ..static_user("alice") };
    let child_of_root = auth::Credentials { parent_user: "root-key".into(), ..static_user("child") };
    let temporary_of_root = auth::Credentials { access_key: "temp".into(), session_token: "t".into(), parent_user: "root-key".into(), expiration: s3lite_time::Timestamp::now() + Duration::from_secs(60), ..Default::default() };
    let replicator = auth::Credentials { parent_user: "someone".into(), ..static_user(SITE_REPLICATOR_SVC_ACC) };

    assert_eq!(token_secret_of(&root, false, &mut || signing(), &alice).unwrap(), "secret-key-1234", "without site replication it is the root key");
    assert_eq!(token_secret_of(&root, true, &mut || signing(), &alice).unwrap(), "signing-key-3");
    assert_eq!(token_secret_of(&root, true, &mut || signing(), &temporary_of_root).unwrap(), "signing-key-3", "a temporary account is signed with it whoever its parent is");
    assert_eq!(token_secret_of(&root, true, &mut || signing(), &child_of_root).unwrap(), "secret-key-1234", "an account of the root account that is no temporary one keeps the root key");
    assert_eq!(token_secret_of(&root, true, &mut || signing(), &replicator).unwrap(), "secret-key-1234", "the replicator account is no concern of the site replication key");
    assert_eq!(token_secret_of(&root, true, &mut || signing(), &service_account("service-secret-1")).unwrap(), "service-secret-1");
    assert!(token_secret_of(&root, true, &mut || Err(anyhow::anyhow!("no key")), &alice).is_err());
}
