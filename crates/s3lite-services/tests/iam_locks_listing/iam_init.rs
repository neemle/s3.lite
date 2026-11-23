//! The start of the IAM system: the retries while the storage or an identity provider is not ready, and the failures it
//! gives up on.
use crate::common::ctx;
use crate::memory_etcd::MemoryEtcd;
use crate::server::{TestServer, apply_config_lines};
use s3lite_iam::{IAMSys, new_iam_sys_with};
use s3lite_ports::hubs::iam::{IamLifecycle, IdentityProviderSettings, UserAdministration};
use s3lite_service_core::cmd::{AuthCtx, BucketMetadataRegistry, BucketQuotaQueries, etcd, iam};
use s3lite_service_core::cmd::hub_ports::{SiteReplicationStartup, TierConfigReloading};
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
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::oidc_provider::Idp;
use std::sync::Arc;
use std::time::Duration;

const HOUR: Duration = Duration::from_secs(3600);

/// An IAM system of the server that has not started yet.
fn fresh_iam(server: &TestServer) -> Arc<IAMSys> {
    Arc::new(new_iam_sys_with(AuthCtx::of(server.app)))
}

fn etcd_client(etcd: &MemoryEtcd) -> Option<Arc<s3lite_etcd::EtcdClient>> {
    Some(etcd.client("s3lite/"))
}

/// A port nobody listens on.
fn closed_address() -> std::net::SocketAddr {
    let reserved = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    reserved.local_addr().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_storage_that_fails_for_good_stops_the_start_before_the_format_is_written() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("init-format-fails", &etcd).await;
    let iam = fresh_iam(&server);
    etcd.fail_with("the cluster is gone for good");

    tokio::time::timeout(Duration::from_secs(30), IAMSys::initialize(&iam, &ctx(), server.objects(), etcd_client(&etcd), HOUR)).await.expect("the start gives up");

    assert!(iam.initialized(), "the store exists, the data was never loaded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_storage_that_is_not_ready_is_retried_until_it_answers() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("init-format-retries", &etcd).await;
    let iam = fresh_iam(&server);
    etcd.fail_with("Server not initialized, please try again");
    let healer = etcd.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        healer.recover();
    });

    tokio::time::timeout(Duration::from_secs(30), IAMSys::initialize(&iam, &ctx(), server.objects(), etcd_client(&etcd), HOUR)).await.expect("the start succeeds once the storage answers");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_that_cannot_be_read_ends_the_start_with_the_data_not_loaded() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("init-load-fails", &etcd).await;
    etcd.write("s3lite/config/iam/users/zed/identity.json", b"{not json");
    let iam = fresh_iam(&server);

    tokio::time::timeout(Duration::from_secs(30), IAMSys::initialize(&iam, &ctx(), server.objects(), etcd_client(&etcd), HOUR)).await.expect("the start gives up");

    let waiting = tokio::time::timeout(Duration::from_millis(300), iam.list_users(&ctx())).await;
    assert!(waiting.is_err(), "the data is not loaded: the listing waits for it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_identity_provider_that_is_not_up_is_waited_for_and_the_start_goes_on_when_it_is() {
    let idp = Idp::start();
    idp.state.lock().unwrap().discovery_status = 503;
    let server = TestServer::start("init-provider-waits").await;
    apply_config_lines(server.app, &[format!("identity_openid config_url={} client_id=cid client_secret=sec role_policy=readonly", idp.config_url())]);
    let iam = fresh_iam(&server);
    let state = idp.state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        state.lock().unwrap().discovery_status = 200;
    });

    // the wait between two attempts is random: up to three seconds
    tokio::time::timeout(Duration::from_secs(30), IAMSys::initialize(&iam, &ctx(), server.objects(), None, HOUR)).await.expect("the start goes on once the provider answers");

    assert!(iam.open_id_config().read().get_role_info().is_some(), "the provider is configured");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn providers_that_cannot_be_configured_keep_the_start_waiting() {
    let server = TestServer::start("init-provider-bad").await;
    let address = closed_address();
    apply_config_lines(
        server.app,
        &[
            "identity_ldap server_addr=127.0.0.1:1 lookup_bind_dn=cn=nobody".to_string(),
            format!("identity_plugin url=http://{address} role_policy=readonly"),
            format!("policy_opa url=http://{address}"),
        ],
    );
    let iam = fresh_iam(&server);

    let start = tokio::time::timeout(Duration::from_millis(1500), IAMSys::initialize(&iam, &ctx(), server.objects(), None, HOUR)).await;

    assert!(start.is_err(), "the providers are never ready: the start keeps waiting");
    assert!(!iam.initialized(), "the store of the IAM is not created before the providers are ready");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_identity_plugin_that_answers_gives_the_node_the_role_it_stands_for() {
    let plugin = HttpServer::start(|_, _| Resp::text(200, "{}"));
    let server = TestServer::start("init-authn").await;
    apply_config_lines(server.app, &[format!("identity_plugin url={} role_policy=readonly", plugin.base())]);
    let iam = fresh_iam(&server);

    tokio::time::timeout(Duration::from_secs(30), IAMSys::initialize(&iam, &ctx(), server.objects(), None, HOUR)).await.expect("the start goes on");

    let roles = iam.roles_map.read().clone();
    assert_eq!(roles.values().collect::<Vec<_>>(), ["readonly"], "the plugin stands for one role: {roles:?}");
}
