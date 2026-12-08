use super::administration_tests::add_reader;
use super::authorization_tests::signed_temporary_key;
use super::test_support::{iam_before_first_load, outage_client, stored_iam_for};
use crate::internal::config::policy::plugin;
use crate::pkg::net::parse_httpurl;
use crate::pkg::policy;
use crate::*;
use base64::DecodeError;
use serde_json::{Map, json};
use s3lite_ctx::Ctx;
use std::sync::Arc;

#[tokio::test]
async fn an_unknown_access_key_is_sought_in_the_store_and_answers_with_no_identity() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();

    let (identity, valid) = iam.check_key(&ctx, "departed-access-key").await.unwrap();

    assert!(!valid, "a key the store does not know is never valid");
    assert!(identity.credentials.access_key.is_empty());
}

#[tokio::test]
async fn a_session_with_an_undecodable_embedded_policy_is_refused_on_the_way_in_and_reported_as_a_parse_error_on_the_way_out() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let claims = Map::from_iter([(policy::SESSION_POLICY_NAME.to_owned(), json!("not base64 at all"))]);
    let credential = signed_temporary_key("report-reader", claims);

    let refused = iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "").await.unwrap_err();
    assert!(format!("{refused:#}").contains("Authentication failed"), "a session whose embedded policy cannot be decoded is never stored: {refused:#}");

    // An external authorization plugin owns the decision and skips the local claim checks, so the record reaches the store as written.
    let endpoint = plugin::new(plugin::Args { url: Some(parse_httpurl("http://authorization.invalid/decide").unwrap()), ..Default::default() }).unwrap();
    iam.auth.iam.set_authz_plugin(Some(Arc::new(endpoint)));
    iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "").await.unwrap();

    let error = iam.get_temporary_account(&ctx, &credential.access_key).await.unwrap_err();
    assert!(error.downcast_ref::<DecodeError>().is_some(), "the account is there, only its embedded policy is unreadable: {error}");
    assert!(!s3lite_errkit::has(&error, &IamError::NoSuchTempAccount), "an unreadable policy is not a missing account");

    let again = iam.get_temporary_account(&ctx, &credential.access_key).await.unwrap_err();
    assert!(again.downcast_ref::<DecodeError>().is_some(), "the failed read must not revoke the session: {again}");
}

#[tokio::test]
async fn before_the_config_is_loaded_the_store_is_asked_once_for_the_key_and_a_failing_load_is_not_a_missing_account() {
    let (client, records) = outage_client();
    let iam = iam_before_first_load(client, SRV_USERS_SYS_TYPE.get());
    let ctx = Ctx::background();

    let (identity, valid) = iam.check_key(&ctx, "departed-access-key").await.unwrap();
    assert!(!valid, "a key neither cached nor in the store is not valid");
    assert!(identity.credentials.access_key.is_empty());

    records.refusing_reads.store(true, std::sync::atomic::Ordering::Relaxed);
    let error = iam.check_key(&ctx, "departed-access-key").await.err()
        .expect("an unreadable store must not look like an unknown account");
    assert!(s3lite_errkit::has(&error, &IamError::IAMNotInitialized), "an unreadable store is an outage, not an unknown account: {error}");
}
