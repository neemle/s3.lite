//! The credential of the site replicator and the metrics of a site, on a running server.
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_types::reloc::{api_errors::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, replication::*, reserved::*, usage::*, usage_cache::*};
use s3lite_iam::*;
use s3lite_replication::*;
use s3lite_site_repl::*;
use s3lite_pools::*;
use super::fixture::{ROOT_ACCESS_KEY, TestServer};
use s3lite_services::cmd::*;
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
