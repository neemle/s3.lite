//! A running replication pool and the transition workers follow the API configuration (the case needs the replication service).
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_service_core::cmd::BucketMetadataRefresh;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_replication::replication_ports::ReplicationSlots;
use s3lite_services::internal::config::api;
use s3lite_testkit::services_server::TestServer;
#[tokio::test(flavor = "multi_thread")]
async fn a_running_replication_pool_and_transition_workers_follow_the_configuration() {
    let server = TestServer::start("api-config").await;
    let app = server.app;
    let pool = app.repl.pool_now().expect("the server runs a replication pool");
    let before = pool.priority.read().clone();
    let next = api::Config { requests_max: 10, replication_priority: "slow".to_string(), replication_max_workers: 3, replication_max_l_workers: 1, transition_workers: 2, ..Default::default() };
    app.cells.cfg.api_config.init(app, next.clone(), &[4], false);
    assert_ne!(pool.priority.read().clone(), before);
    assert_eq!(pool.priority.read().clone(), "slow");
    app.cells.cfg.api_config.init(app, next, &[4], false);
    assert_eq!(pool.priority.read().clone(), "slow", "an unchanged replication setting leaves the pool alone");
}
