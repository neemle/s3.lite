//! Users of the built-in identity provider through the IAM system of a running server: creation, validation,
//! status, listing, deletion, and what a restart (a second load of the stored data) finds.
use crate::common::{ctx, disabled_user_request, text, user_request};
use crate::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_services::admin_types::{ACCOUNT_DISABLED, ACCOUNT_ENABLED};
use s3lite_ports::hubs::iam::{CredentialLookup, IamPeerReload, UserAdministration};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::iam;
use s3lite_service_core::cmd::hub_ports::{IamPeerBroadcast, PoolDecommissionControl};
use s3lite_types::reloc::iam::REG_USER;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_root_user_is_always_valid_and_needs_no_stored_record() {
    let server = TestServer::start("users-root").await;
    let (identity, valid) = server.iam().check_key(&ctx(), ROOT_ACCESS_KEY).await.unwrap();
    assert!(valid);
    assert_eq!(identity.credentials.secret_key, ROOT_SECRET_KEY);
    let (_, found) = server.iam().get_user(&ctx(), "nobody").await;
    assert!(!found, "an unknown access key is not a user");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_is_validated_created_listed_disabled_and_deleted() {
    let server = TestServer::start("users-life").await;
    let iam = server.iam();
    let ctx = ctx();

    assert!(iam.create_user(&ctx, "ab", user_request("secretsecret")).await.is_err(), "the access key is too short");
    assert!(iam.create_user(&ctx, "al,ice", user_request("secretsecret")).await.is_err(), "the access key has a reserved character");
    assert!(iam.create_user(&ctx, "al=ice", user_request("secretsecret")).await.is_err(), "the access key has a reserved character");
    assert!(iam.create_user(&ctx, "alice", user_request("short")).await.is_err(), "the secret key is too short");

    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let (identity, valid) = iam.check_key(&ctx, "alice").await.unwrap();
    assert!(valid);
    assert_eq!(identity.credentials.secret_key, "alice-secret-key");

    let info = iam.get_user_info(&ctx, "alice").await.unwrap();
    assert_eq!(info.status, ACCOUNT_ENABLED);
    assert!(info.policy_name.is_empty() && info.member_of.is_empty());
    let users = iam.list_users(&ctx).await.unwrap();
    assert_eq!(users["alice"].status, ACCOUNT_ENABLED);
    assert!(!users.contains_key(ROOT_ACCESS_KEY), "the root user is not listed");

    iam.set_user_status(&ctx, "alice", ACCOUNT_DISABLED).await.unwrap();
    let (_, valid) = iam.check_key(&ctx, "alice").await.unwrap();
    assert!(!valid, "a disabled user does not authenticate");
    assert_eq!(iam.get_user_info(&ctx, "alice").await.unwrap().status, ACCOUNT_DISABLED);
    iam.set_user_status(&ctx, "alice", ACCOUNT_ENABLED).await.unwrap();
    assert!(iam.check_key(&ctx, "alice").await.unwrap().1);
    assert!(text(iam.set_user_status(&ctx, "nobody", ACCOUNT_ENABLED).await).contains("does not exist"));

    iam.delete_user(&ctx, "alice", true).await.unwrap();
    assert!(!iam.get_user(&ctx, "alice").await.1);
    assert!(text(iam.get_user_info(&ctx, "alice").await).contains("does not exist"));
    assert!(iam.list_users(&ctx).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_created_disabled_stays_disabled() {
    let server = TestServer::start("users-disabled").await;
    let iam = server.iam();
    iam.create_user(&ctx(), "bob", disabled_user_request("bob-secret-key")).await.unwrap();
    assert!(!iam.check_key(&ctx(), "bob").await.unwrap().1);
    assert_eq!(iam.get_user_info(&ctx(), "bob").await.unwrap().status, ACCOUNT_DISABLED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_a_server_stored_are_found_again_when_the_data_is_loaded() {
    let server = TestServer::start("users-reload").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "carol", user_request("carol-secret-key")).await.unwrap();
    iam.create_user(&ctx, "dave", user_request("dave-secret-key")).await.unwrap();
    iam.set_user_status(&ctx, "dave", ACCOUNT_DISABLED).await.unwrap();

    iam.load(&ctx, false).await.unwrap();
    let users = iam.list_users(&ctx).await.unwrap();
    assert_eq!((users["carol"].status.clone(), users["dave"].status.clone()), (ACCOUNT_ENABLED, ACCOUNT_DISABLED));
    assert!(iam.load_user_by_access_key(&ctx, "carol", REG_USER).await.is_ok());
    assert!(iam.load_user_by_access_key(&ctx, "nobody", REG_USER).await.is_ok(), "a user that is gone is forgotten, not an error");
    iam.delete_user(&ctx, "carol", false).await.unwrap();
    iam.load_user_after_delete(&ctx, "carol").await.unwrap();
    assert!(!iam.get_user(&ctx, "carol").await.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_and_the_temporary_and_service_account_checks_agree() {
    let server = TestServer::start("users-kinds").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "erin", user_request("erin-secret-key")).await.unwrap();
    assert_eq!(iam.is_temp_user("erin").unwrap(), (false, String::new()));
    assert_eq!(iam.is_service_account("erin").unwrap(), (false, String::new()));
    assert!(iam.is_temp_user("nobody").is_err());
    assert!(iam.is_service_account("nobody").is_err());
}
