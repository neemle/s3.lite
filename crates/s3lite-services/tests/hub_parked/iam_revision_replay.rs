//! The IAM revision helpers that need a running server: the healing of the deletions on a site that is no part of a setup,
//! and the cleanup of expired session identities when the context is over or a cleanup failed earlier.
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::cmd::auth;
use s3lite_types::reloc::iam::{STS_USER, get_user_identity_path};
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_iam::{
    AuthPorts, IamExpirationCleanupState, IamStoreSlots, best_effort_iam_expiration,
    expire_iamsts_config, with_iam_expiration_cleanup,
};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_service_core::cmd::hub_ports::SiteReplicationHealing;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use super::fixture::TestServer;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_site_without_a_setup_has_no_deletions_to_replay() {
    let server = TestServer::start("iam-rev-alone").await;
    let site = &server.app.repl.site_replication_sys;
    site.heal_iam_deletions(&Ctx::background()).await.expect("nothing to do without a setup");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_cleanup_of_an_expired_identity_stops_when_the_context_is_over_or_a_cleanup_failed() {
    let server = TestServer::start("iam-rev-cleanup").await;
    let (auth, store) = (AuthCtx::of(server.app), server.app.iam.store());
    let path = get_user_identity_path("session-1", STS_USER);

    let cancelled = Ctx::background().child();
    cancelled.cancel();
    best_effort_iam_expiration(&auth, &cancelled, store.iam_storage_api.as_ref(), &path).await;

    let ctx = with_iam_expiration_cleanup(&Ctx::background());
    assert!(with_iam_expiration_cleanup(&ctx).value::<std::sync::Arc<IamExpirationCleanupState>>().is_some(), "an existing state is kept");
    let state = ctx.value::<std::sync::Arc<IamExpirationCleanupState>>().expect("the state");
    state.failed.store(true, Ordering::SeqCst);
    best_effort_iam_expiration(&auth, &ctx, store.iam_storage_api.as_ref(), &path).await;
    assert!(state.failed.load(Ordering::SeqCst));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_expiry_of_a_session_identity_reports_a_storage_that_fails() {
    let server = TestServer::start("iam-rev-expire").await;
    let store = server.app.iam.store();
    let path = get_user_identity_path("session-4", STS_USER);
    expire_iamsts_config(&Ctx::background(), store.iam_storage_api.as_ref(), &path).await.expect("nothing stored: nothing to delete");
    let cancelled = Ctx::background().child();
    cancelled.cancel();
    let failed = expire_iamsts_config(&cancelled, store.iam_storage_api.as_ref(), &path).await;
    assert!(failed.is_err(), "the storage does not answer a context that is over");
}
