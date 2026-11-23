//! The internal name of a user by the provider that knows it, and what the claims of an access key say about its provider.
use s3lite_types::domain::types::typed_errors::IamError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::cmd::auth;
use s3lite_types::reloc::iam::LDAP_USER;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_iam::{iam_sys, iam_system};
use s3lite_ports::hubs::iam::{UserAdministration, ldap};
use s3lite_service_core::cmd::{
    AuthCtx, ROLE_ARN_CLAIM, get_user_with_provider_with, populate_provider_info_from_claims,
};
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use super::fixture::TestServer;
use s3lite_services::admin_types;
use s3lite_ctx::Ctx;
use std::collections::HashMap;

#[tokio::test(flavor = "multi_thread")]
async fn a_user_is_named_by_its_provider_and_a_provider_that_does_not_know_it_refuses() {
    let server = TestServer::start("user-providers").await;
    let (auth, ctx) = (AuthCtx::of(server.app), Ctx::background());
    let iam_sys = iam_system(&server.app.iam);
    let request = admin_types::AddOrUpdateUserReq { secret_key: "usersecretkey12345".to_string(), policy: String::new(), status: admin_types::ACCOUNT_ENABLED };
    iam_sys.create_user(&ctx, "known-user", request).await.expect("user");

    let provider = |name: &'static str, user: &'static str, validate: bool| {
        let (auth, ctx) = (auth, ctx.clone());
        async move { get_user_with_provider_with(&auth, &ctx, name, user, validate).await }
    };
    assert_eq!(provider(admin_types::BUILTIN_PROVIDER, "known-user", true).await.unwrap(), "known-user");
    assert_eq!(provider(admin_types::BUILTIN_PROVIDER, "unknown-user", false).await.unwrap(), "unknown-user", "a user that is not validated is taken as it is");
    let missing = provider(admin_types::BUILTIN_PROVIDER, "unknown-user", true).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &IamError::NoSuchUser), "{missing}");

    let ldap = provider(admin_types::LDAP_PROVIDER, "known-user", false).await.unwrap_err();
    assert!(s3lite_errkit::has(&ldap, &IamError::IAMActionNotAllowed), "a server without LDAP users has no LDAP provider: {ldap}");
    let other = provider("custom", "known-user", false).await.unwrap_err();
    assert!(s3lite_errkit::has(&other, &IamError::IAMActionNotAllowed), "{other}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_provider_info_of_an_access_key_carries_what_its_claims_say() {
    let server = TestServer::start("provider-info").await;
    let auth = AuthCtx::of(server.app);
    let claims = HashMap::from([(LDAP_USER.to_string(), serde_json::json!("uid=a,dc=example"))]);

    let mut ldap = admin_types::InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&auth, &claims, admin_types::LDAP_PROVIDER, &mut ldap);
    assert_eq!(ldap.user_provider, admin_types::LDAP_PROVIDER);
    assert_eq!(ldap.ldap_specific_info.username, "uid=a,dc=example");

    let mut builtin = admin_types::InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&auth, &claims, admin_types::BUILTIN_PROVIDER, &mut builtin);
    assert_eq!(builtin.user_provider, admin_types::BUILTIN_PROVIDER);
    assert!(builtin.ldap_specific_info.username.is_empty(), "only the LDAP provider reads the LDAP claims");

    let mut open_id = admin_types::InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&auth, &HashMap::from([(ROLE_ARN_CLAIM.to_string(), serde_json::json!("arn:unknown"))]), admin_types::OPEN_ID_PROVIDER, &mut open_id);
    assert_eq!(open_id.user_provider, admin_types::OPEN_ID_PROVIDER);
    assert!(open_id.open_id_specific_info.config_name.is_empty(), "no configuration has this role");
}
