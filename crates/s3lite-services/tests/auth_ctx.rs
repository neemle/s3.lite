//! `AuthCtx` and the IAM system built over it (AppState step B, lane 2): authentication reads the contexts it was
//! given, so two states with different root credentials answer differently in one process.
use s3lite_ctx::Ctx;
use s3lite_iam::{AuthPorts, IAMStoreSys, IAMSys, IamStoreSlots, new_iam_object_store, new_iam_sys_with};
use s3lite_ports::hubs::iam::{CredentialLookup, IamLifecycle};
use s3lite_request_auth::auth_handler::get_claims_from_token_with;
use s3lite_service_core::cmd::{AppState, AuthCtx, BucketMetadataRegistry};
use s3lite_service_core::cmd::request_auth_types::get_claims_from_token_with_secret_with;
use s3lite_types::reloc::iam::SRV_USERS_SYS_TYPE;
use s3lite_xl_storage::cmd::access;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::auth;
use std::sync::Arc;

fn state_with_root(access: &str, secret: &str) -> &'static AppState {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    *state.iam.active_cred.write() = auth::Credentials { access_key: access.to_string(), secret_key: secret.to_string(), ..Default::default() };
    state
}

fn ctx_of(state: &'static AppState) -> AuthCtx<'static> {
    AuthCtx::of(state)
}

fn session_token_signed_with(secret: &str) -> String {
    let mut claims = serde_json::Map::new();
    claims.insert("foo".to_string(), serde_json::json!("bar"));
    auth::get_new_credentials_with_metadata(&mut claims, secret).expect("credentials").session_token
}

#[test]
fn claims_are_checked_against_the_secret_of_the_given_state() {
    let auth_ctx = ctx_of(state_with_root("root-a", "secret-AAAAAAAA"));
    let second_auth_ctx = ctx_of(state_with_root("root-b", "secret-BBBBBBBB"));
    let token = session_token_signed_with("secret-AAAAAAAA");
    // a wrong candidate secret falls back to the active credential of the state
    let claims = get_claims_from_token_with_secret_with(&auth_ctx, &token, "not-the-secret").expect("verified by A's root secret");
    assert_eq!(claims.map().get("foo"), Some(&serde_json::json!("bar")));
    assert!(get_claims_from_token_with_secret_with(&second_auth_ctx, &token, "not-the-secret").is_err(), "B does not know A's secret");
}

#[test]
fn the_token_of_the_state_is_decoded_without_a_candidate_secret() {
    let auth_ctx = ctx_of(state_with_root("root-a", "secret-AAAAAAAA"));
    let token = session_token_signed_with("secret-AAAAAAAA");
    let claims = get_claims_from_token_with(&auth_ctx, &token).expect("decoded");
    assert_eq!(claims.get("foo"), Some(&serde_json::json!("bar")));
}

fn installed_iam(state: &'static AppState) -> IAMSys {
    let auth = ctx_of(state);
    let sys = new_iam_sys_with(auth);
    let store = IAMStoreSys {
        iam_storage_api: Arc::new(new_iam_object_store(None, SRV_USERS_SYS_TYPE.to_string(), auth)),
        write_mu: Default::default(),
        group: None,
        policy: None,
        auth,
    };
    *sys.store.write() = Some(Arc::new(store));
    sys
}

#[tokio::test]
async fn an_iam_system_answers_for_the_root_credential_of_its_own_state() {
    let (test_state_with_root, root_b_state) = (state_with_root("root-a", "secret-AAAAAAAA"), state_with_root("root-b", "secret-BBBBBBBB"));
    let (sa, sb) = (installed_iam(test_state_with_root), installed_iam(root_b_state));
    let ctx = Ctx::background();
    let (ua, oka) = sa.check_key(&ctx, "root-a").await.unwrap();
    assert!(oka);
    assert_eq!(ua.credentials.secret_key, "secret-AAAAAAAA");
    let (ub, okb) = sb.check_key(&ctx, "root-b").await.unwrap();
    assert!(okb);
    assert_eq!(ub.credentials.secret_key, "secret-BBBBBBBB");
}

#[test]
fn an_iam_system_without_a_store_is_not_initialized() {
    let sys = new_iam_sys_with(ctx_of(state_with_root("root-a", "secret-AAAAAAAA")));
    assert!(!sys.initialized());
}
