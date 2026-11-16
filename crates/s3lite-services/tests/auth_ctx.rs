//! `AuthCtx` and the IAM system built over it (AppState step B, lane 2): authentication reads the contexts it was
//! given, so two states with different root credentials answer differently in one process.
#![allow(non_snake_case)]
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use std::sync::Arc;

fn state_with_root(access: &str, secret: &str) -> &'static AppState {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    *state.iam.active_cred.write() = auth::Credentials { AccessKey: access.to_string(), SecretKey: secret.to_string(), ..Default::default() };
    state
}

fn ctx_of(state: &'static AppState) -> AuthCtx<'static> {
    AuthCtx::new(&state.iam, &state.cfg)
}

fn session_token_signed_with(secret: &str) -> String {
    let mut claims = serde_json::Map::new();
    claims.insert("foo".to_string(), serde_json::json!("bar"));
    auth::GetNewCredentialsWithMetadata(&mut claims, secret).expect("credentials").SessionToken
}

#[test]
fn the_global_context_is_the_process_state() {
    let g = AuthCtx::global();
    assert!(std::ptr::eq(g.iam, &app().iam));
    assert!(std::ptr::eq(g.cfg, &app().cfg));
}

#[test]
fn claims_are_checked_against_the_secret_of_the_given_state() {
    let a = ctx_of(state_with_root("root-a", "secret-AAAAAAAA"));
    let b = ctx_of(state_with_root("root-b", "secret-BBBBBBBB"));
    let token = session_token_signed_with("secret-AAAAAAAA");
    // a wrong candidate secret falls back to the active credential of the state
    let claims = getClaimsFromTokenWithSecretWith(&a, &token, "not-the-secret").expect("verified by A's root secret");
    assert_eq!(claims.Map().get("foo"), Some(&serde_json::json!("bar")));
    assert!(getClaimsFromTokenWithSecretWith(&b, &token, "not-the-secret").is_err(), "B does not know A's secret");
}

#[test]
fn the_token_of_the_state_is_decoded_without_a_candidate_secret() {
    let a = ctx_of(state_with_root("root-a", "secret-AAAAAAAA"));
    let token = session_token_signed_with("secret-AAAAAAAA");
    let claims = getClaimsFromTokenWith(&a, &token).expect("decoded");
    assert_eq!(claims.get("foo"), Some(&serde_json::json!("bar")));
}

fn installed_iam(state: &'static AppState) -> IAMSys {
    let auth = ctx_of(state);
    let sys = NewIAMSysWith(auth);
    let store = IAMStoreSys {
        IAMStorageAPI: Arc::new(newIAMObjectStore(None, SrvUsersSysType.to_string(), auth)),
        writeMu: Default::default(),
        group: None,
        policy: None,
        auth,
    };
    *sys.store.write() = Some(Arc::new(store));
    sys
}

#[tokio::test]
async fn an_iam_system_answers_for_the_root_credential_of_its_own_state() {
    let (a, b) = (state_with_root("root-a", "secret-AAAAAAAA"), state_with_root("root-b", "secret-BBBBBBBB"));
    let (sa, sb) = (installed_iam(a), installed_iam(b));
    let ctx = Ctx::background();
    let (ua, oka) = sa.CheckKey(&ctx, "root-a").await.unwrap();
    assert!(oka);
    assert_eq!(ua.Credentials.SecretKey, "secret-AAAAAAAA");
    let (ub, okb) = sb.CheckKey(&ctx, "root-b").await.unwrap();
    assert!(okb);
    assert_eq!(ub.Credentials.SecretKey, "secret-BBBBBBBB");
}

#[test]
fn an_iam_system_without_a_store_is_not_initialized() {
    let sys = NewIAMSysWith(ctx_of(state_with_root("root-a", "secret-AAAAAAAA")));
    assert!(!sys.Initialized());
}
