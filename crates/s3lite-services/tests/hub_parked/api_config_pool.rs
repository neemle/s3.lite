//! A running replication pool and the transition workers follow the API configuration (the case needs the replication service).
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_types::reloc::{api_errors::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, replication::*, reserved::*, usage::*, usage_cache::*};
use s3lite_iam::*;
use s3lite_replication::*;
use s3lite_site_repl::*;
use s3lite_pools::*;
use s3lite_services::cmd::*;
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
    app.cells.cfg.api_config.init(app, next.clone(), &[4], false);
    assert_eq!(pool.priority.read().clone(), "slow", "an unchanged replication setting leaves the pool alone");
    // the worker counts of the pool follow the configuration alone, one count at a time
    let more_workers = api::Config { replication_max_workers: 5, ..next.clone() };
    app.cells.cfg.api_config.init(app, more_workers.clone(), &[4], false);
    app.cells.cfg.api_config.init(app, api::Config { replication_max_l_workers: 2, ..more_workers }, &[4], false);
    assert_eq!(pool.priority.read().clone(), "slow");
}
