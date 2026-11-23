//! The credential of the site replicator and the metrics of a site, on a running server.
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_types::reloc::iam::NewServiceAccountOpts;
use s3lite_iam::AuthPorts;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_service_core::cmd::hub_ports::{
    IamAccountPeerBroadcast, LifecycleSysHandle, ReplicationStatsReports,
    SiteReplicationDiagnostics,
};
use s3lite_service_core::cmd::site_replication_types::{ERR_SR_NOT_ENABLED, SITE_REPLICATOR_SVC_ACC, SiteReplicatorCred};
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_site_repl::site_replication::site_replication_system;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use super::fixture::{ROOT_ACCESS_KEY, TestServer};
use s3lite_ports::hubs::iam::ServiceAccountAdministration;
use s3lite_ctx::Ctx;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_secret_of_the_site_replicator_is_loaded_once_and_then_kept() {
    let server = TestServer::start("sr-cred").await;
    let credential = SiteReplicatorCred::default();
    assert!(!credential.is_valid());
    assert!(credential.get_value(&server.app.iam).await.is_err(), "the account does not exist yet");

    let options = NewServiceAccountOpts { access_key: SITE_REPLICATOR_SVC_ACC.to_string(), secret_key: "replicator-secret".to_string(), allow_site_replicator_account: true, ..Default::default() };
    server.app.iam.iam_sys.new_service_account(&Ctx::background(), ROOT_ACCESS_KEY, Vec::new(), options).await.expect("the service account");
    assert_eq!(credential.get_value(&server.app.iam).await.unwrap(), "replicator-secret");
    assert!(credential.is_valid());
    server.app.iam.iam_sys.delete_service_account(&Ctx::background(), SITE_REPLICATOR_SVC_ACC, true).await.expect("deleted");
    assert_eq!(credential.get_value(&server.app.iam).await.unwrap(), "replicator-secret", "the loaded secret is cached");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_metrics_of_the_site_need_a_setup_and_report_the_uptime() {
    let server = TestServer::start("sr-metrics").await;
    let site = site_replication_system(&server.app.repl);
    assert_eq!(site.get_site_metrics().await.unwrap_err().to_string(), ERR_SR_NOT_ENABLED.to_string());
    *site.enabled.write() = true;
    let summary = site.get_site_metrics().await.expect("metrics of the node");
    assert!(summary.uptime >= 0);
    *site.enabled.write() = false;
}
