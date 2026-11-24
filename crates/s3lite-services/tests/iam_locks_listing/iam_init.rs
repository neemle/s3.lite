//! The start of the IAM system: the retries while the storage or an identity provider is not ready, and the failures it
//! gives up on.
use crate::common::ctx;
use crate::memory_etcd::MemoryEtcd;
use crate::server::{TestServer, apply_config_lines};
use s3lite_services::cmd::*;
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

    // (the wait between two attempts is random, up to three seconds: the providers are asked at least twice)
    let start = tokio::time::timeout(Duration::from_secs(5), IAMSys::initialize(&iam, &ctx(), server.objects(), None, HOUR)).await;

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_load_that_meets_a_storage_that_is_not_ready_is_repeated_until_it_answers() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("init-load-retries", &etcd).await;
    let iam = fresh_iam(&server);
    etcd.fail_reads_below("s3lite/config/iam/users/", "Server not initialized, please try again");
    let healer = etcd.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        healer.recover();
    });

    tokio::time::timeout(Duration::from_secs(30), IAMSys::initialize(&iam, &ctx(), server.objects(), etcd_client(&etcd), HOUR)).await.expect("the start succeeds once the storage answers");

    assert!(tokio::time::timeout(Duration::from_secs(5), iam.list_users(&ctx())).await.is_ok(), "the data was loaded in the end");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_routines_of_a_node_end_with_the_context_they_were_started_with() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("init-routines-end", &etcd).await;
    let iam = fresh_iam(&server);
    let routines = ctx().child();
    IAMSys::initialize(&iam, &routines, server.objects(), etcd_client(&etcd), HOUR).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let started = etcd.watches_started();
    assert!(started >= 1, "the watcher is up");

    routines.cancel();
    tokio::time::sleep(Duration::from_millis(1500)).await;

    assert_eq!(etcd.watches_started(), started, "the watcher does not start again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_x509_settings_of_the_sts_api_are_warned_about_when_they_are_unsafe_or_wrong() {
    for (tag, enabled, expected) in [("init-tls-skip", "on", true), ("init-tls-wrong", "sometimes", false)] {
        let server = TestServer::start(tag).await;
        apply_config_lines(server.app, &["identity_tls skip_verify=on".to_string()]);
        let iam = fresh_iam(&server);
        s3lite_kernel::pkg::envname::override_var("S3LITE_IDENTITY_TLS_ENABLE", Some(enabled));
        let started = tokio::time::timeout(Duration::from_secs(30), IAMSys::initialize(&iam, &ctx(), server.objects(), None, HOUR)).await;
        s3lite_kernel::pkg::envname::drop_override("S3LITE_IDENTITY_TLS_ENABLE");
        started.expect("the start goes on");
        assert_eq!(iam.sts_tls_config().read().insecure_skip_verify, expected, "{enabled}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_authorization_plugin_that_cannot_be_configured_keeps_the_start_waiting_while_the_other_providers_are_ready() {
    let server = TestServer::start("init-authz-bad").await;
    let address = closed_address();
    apply_config_lines(server.app, &[format!("policy_plugin url=http://{address}"), format!("policy_opa url=http://{address}")]);
    let iam = fresh_iam(&server);

    let start = tokio::time::timeout(Duration::from_millis(1500), IAMSys::initialize(&iam, &ctx(), server.objects(), None, HOUR)).await;

    assert!(start.is_err(), "the plugin is never ready");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_identity_plugin_that_cannot_be_reached_keeps_the_start_waiting_while_the_other_providers_are_ready() {
    let server = TestServer::start("init-authn-bad").await;
    apply_config_lines(server.app, &[format!("identity_plugin url=http://{} role_policy=readonly", closed_address())]);
    let iam = fresh_iam(&server);

    let start = tokio::time::timeout(Duration::from_millis(1500), IAMSys::initialize(&iam, &ctx(), server.objects(), None, HOUR)).await;

    assert!(start.is_err(), "the plugin is never ready");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_that_has_not_started_deletes_no_service_account() {
    let server = TestServer::start("init-not-started").await;
    let iam = fresh_iam(&server);

    assert!(iam.delete_service_account(&ctx(), "svcacct1", false).await.is_err());
}
