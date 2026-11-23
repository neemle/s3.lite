//! The IAM system on a server: the credential of the site replicator it takes from storage on a load, and what it answers
//! about a user before its data is loaded.
use s3lite_types::domain::types::typed_errors::IamError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::reloc::iam::NewServiceAccountOpts;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_iam::{AuthPorts, iam_system, new_iam_sys_with};
use s3lite_ports::hubs::iam::{ServiceAccountAdministration, UserAdministration};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AuthCtx, iam};
use s3lite_service_core::cmd::site_replication_types::SITE_REPLICATOR_SVC_ACC;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use super::fixture::{ROOT_ACCESS_KEY, TestServer};
use s3lite_ctx::Ctx;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_site_replicator_account_in_storage_gives_the_node_the_credential_of_the_replicator() {
    let server = TestServer::start("iam-sys-replicator").await;
    let iam = iam_system(&server.app.iam);
    assert!(!server.app.repl.site_replicator_cred.is_valid(), "no replicator account yet");
    let options = NewServiceAccountOpts { access_key: SITE_REPLICATOR_SVC_ACC.to_string(), secret_key: "replicator-secret-key".to_string(), allow_site_replicator_account: true, ..Default::default() };
    iam.new_service_account(&Ctx::background(), ROOT_ACCESS_KEY, Vec::new(), options).await.expect("the replicator account");

    iam.load(&Ctx::background(), false).await.expect("the load");

    assert!(server.app.repl.site_replicator_cred.is_valid(), "the load found the account and took its secret");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_is_looked_up_in_storage_while_the_data_is_not_loaded_yet() {
    let server = TestServer::start("iam-sys-unloaded").await;
    let idle = Arc::new(new_iam_sys_with(AuthCtx::of(server.app)));
    idle.init_store(server.objects(), None);

    let missing = idle.get_user_info(&Ctx::background(), "nobody").await.unwrap_err();

    assert!(s3lite_errkit::has(&missing, &IamError::NoSuchUser), "{missing:#}");
}
