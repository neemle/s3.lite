//! IAM without a usable store or with a failing one: what the lookups of a key and the group calls answer.
use crate::common::ctx;
use crate::memory_etcd::MemoryEtcd;
use crate::server::TestServer;
use s3lite_services::admin_types::{ACCOUNT_ENABLED, AddOrUpdateUserReq};
use s3lite_iam::new_iam_sys_with;
use s3lite_ports::hubs::iam::{
    CredentialLookup, GroupAdministration, ServiceAccountAdministration, TemporaryCredentials,
    UserAdministration,
};
use s3lite_service_core::cmd::{AppState, AuthCtx, etcd, iam};
use s3lite_types::domain::types::typed_errors::{IamError, PeerError};
use s3lite_types::reloc::iam::NewServiceAccountOpts;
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
async fn an_iam_that_is_not_initialized_knows_no_key_and_changes_no_group() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let iam = new_iam_sys_with(AuthCtx::of(app));

    let (identity, valid) = iam.check_key(&ctx(), "anyone").await.expect("a lookup before the start is no error");
    assert!(!valid && identity.credentials.access_key.is_empty());
    assert!(!iam.get_user(&ctx(), "anyone").await.1);
    let (_, removal) = iam.remove_users_from_group(&ctx(), "devs", vec!["alice".to_string()]).await;
    assert_eq!(removal.expect_err("refused").to_string(), PeerError::ServerNotInitialized.to_string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_the_storage_cannot_be_asked_about_is_answered_with_the_initializing_error_and_known_keys_are_not_affected() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("keys-etcd-down", &etcd).await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), policy: String::new(), status: ACCOUNT_ENABLED }).await.unwrap();

    etcd.fail_with("etcdserver: no leader");
    let error = iam.check_key(&ctx(), "nobody").await.err().expect("the storage is down");
    assert_eq!(error.to_string(), IamError::IAMNotInitialized.to_string());
    assert!(!iam.get_user(&ctx(), "nobody").await.1, "a lookup that failed finds nobody");
    let (known, valid) = iam.check_key(&ctx(), "alice").await.expect("a cached key needs no storage");
    assert!(valid && known.credentials.access_key == "alice");

    etcd.recover();
    let (_, valid) = iam.check_key(&ctx(), "nobody").await.expect("the storage is back");
    assert!(!valid, "and the key is unknown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_root_user_is_always_a_valid_key_and_a_group_name_may_not_hold_reserved_characters() {
    let server = TestServer::start("keys-root").await;
    let iam = server.iam();
    let (root, valid) = iam.check_key(&ctx(), crate::server::ROOT_ACCESS_KEY).await.expect("the root user");
    assert!(valid && root.credentials.access_key == crate::server::ROOT_ACCESS_KEY);
    let error = iam.add_users_to_group(&ctx(), "dev,s", vec!["alice".to_string()]).await.expect_err("a comma is reserved");
    assert_eq!(error.to_string(), IamError::GroupNameContainsReservedChars.to_string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_is_no_temporary_account() {
    let server = TestServer::start("keys-svc-not-temp").await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), policy: String::new(), status: ACCOUNT_ENABLED }).await.unwrap();
    iam.new_service_account(&ctx(), "alice", Vec::new(), NewServiceAccountOpts { access_key: "svc-of-alice".into(), secret_key: "svc-of-alice-secret".into(), ..Default::default() }).await.unwrap();

    let error = iam.get_temporary_account(&ctx(), "svc-of-alice").await.expect_err("a service account is not temporary");

    assert_eq!(error.to_string(), IamError::NoSuchTempAccount.to_string());
}
