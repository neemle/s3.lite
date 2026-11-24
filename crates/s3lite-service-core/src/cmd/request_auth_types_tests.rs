use super::*;
use std::time::Duration;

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
