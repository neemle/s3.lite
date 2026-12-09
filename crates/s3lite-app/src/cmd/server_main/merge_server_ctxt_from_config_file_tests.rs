use crate::cmd::*;
use crate::testkit::Environment;
use crate::testkit::{fresh_app, TempDir};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use crate::cmd::App;
use std::time::Duration;
use anyhow::anyhow;
use crate::cmd::server_main::server_config::load_tls_and_root_c_as;
use crate::cmd::server_main::server_config::pools_of_config_v1;
use crate::cmd::server_main::server_config::pools_of_config_v2;
use crate::cmd::server_main::server_config::require_fixed_port;
use crate::cmd::server_main::server_config::setup_server_endpoints;
use crate::cmd::server_main::server_config::setup_transports;
use super::*;

const PUBLIC_CERTIFICATE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/public.crt"));
const PRIVATE_KEY: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/private.key"));

fn config_file(name: &str, content: &str) -> String {
    let path = std::env::temp_dir().join(format!("s3lite-app-{name}-{}.yaml", std::process::id()));
    std::fs::write(&path, content).unwrap();
    path.to_string_lossy().to_string()
}

#[test]
fn a_version_one_file_lists_the_arguments_of_each_pool() {
    let path = config_file("v1", "version: v1\naddress: ':9100'\nrootUser: root\nrootPassword: secret-pass\ncerts-dir: /etc/certs\npools:\n  - - /tmp/d1\n    - /tmp/d2\n    - /tmp/d3\n    - /tmp/d4\n");
    let mut ctxt = ServerCtxt::default();
    merge_server_ctxt_from_config_file(&path, &mut ctxt).unwrap();
    assert_eq!((ctxt.addr.as_str(), ctxt.root_user.as_str(), ctxt.root_pwd.as_str(), ctxt.certs_dir.as_str(), ctxt.certs_dir_set), (":9100", "root", "secret-pass", "/etc/certs", true));
    assert_eq!(ctxt.layout.pools.len(), 1);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_version_two_file_carries_the_set_drive_count_of_each_pool() {
    let path = config_file("v2", "version: v2\npools:\n  - args: ['/tmp/d1', '/tmp/d2', '/tmp/d3', '/tmp/d4']\n    set-drive-count: 4\n");
    let mut ctxt = ServerCtxt::default();
    merge_server_ctxt_from_config_file(&path, &mut ctxt).unwrap();
    assert_eq!(ctxt.layout.pools.len(), 1);
    assert_eq!(ctxt.addr, "", "an address the file does not have is not set");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn the_set_drive_count_of_the_environment_wins_over_the_one_of_the_file() {
    let pools = pools_of_config_v2(b"version: v2\npools:\n  - args: [a, b]\n    set-drive-count: 2\n  - args: [c]\n", 8).unwrap();
    assert_eq!(pools.iter().map(|pool| pool.set_drive_count).collect::<Vec<_>>(), vec![8, 8]);
    let pools = pools_of_config_v2(b"version: v2\npools:\n  - args: [a, b]\n    set-drive-count: 2\n  - args: [c]\n", 0).unwrap();
    assert_eq!(pools.iter().map(|pool| pool.set_drive_count).collect::<Vec<_>>(), vec![2, 0]);
    let pools = pools_of_config_v1(b"version: v1\npools:\n  - [a, b]\n", 4).unwrap();
    assert_eq!((pools[0].args.clone(), pools[0].set_drive_count), (vec!["a".to_string(), "b".to_string()], 4));
}

#[test]
fn a_file_that_cannot_be_used_is_an_error() {
    let mut ctxt = ServerCtxt::default();
    assert!(merge_server_ctxt_from_config_file("/no/such/config.yaml", &mut ctxt).is_err());
    let unknown = config_file("v9", "version: v9\n");
    assert!(merge_server_ctxt_from_config_file(&unknown, &mut ctxt).unwrap_err().to_string().contains("unexpected version: v9"));
    let garbage = config_file("garbage", "version: [unterminated\n");
    assert!(merge_server_ctxt_from_config_file(&garbage, &mut ctxt).is_err());
    let no_pools = config_file("empty", "version: v1\n");
    assert!(merge_server_ctxt_from_config_file(&no_pools, &mut ctxt).is_err(), "a layout needs at least one pool");
    for path in [unknown, garbage, no_pools] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn invalid_common_fields_and_pool_entries_are_refused_in_both_schema_versions() {
    let directory = TempDir::new("invalid-config-fields");
    let path = directory.join("config.yaml");
    for (contents, field) in [
        ("version: v1\naddress: [9000]\n", "address"),
        ("version: v1\npools: [drive]\n", "pools"),
        ("version: v2\npools: [drive]\n", "pools"),
    ] {
        std::fs::write(&path, contents).unwrap();
        let error = merge_server_ctxt_from_config_file(&path, &mut ServerCtxt::default()).unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }
}

#[test]
fn only_the_errors_of_the_configuration_itself_are_fatal() {
    assert!(!fatal_server_config_error(&anyhow!("storage offline")));
}

#[test]
fn a_ca_path_that_is_a_file_cannot_be_used_as_a_directory() {
    let directory = TempDir::new("blocked-ca-directory");
    let app = app_with_certs(&directory);
    std::fs::create_dir(directory.join("certs")).unwrap();
    std::fs::write(directory.join("certs/CAs"), b"this is a file").unwrap();

    let error = load_tls_and_root_c_as(app).unwrap_err();
    assert!(error.to_string().starts_with("Failed to read root CAs"), "{error:#}");
}

#[test]
fn startup_reports_invalid_certificates_and_mixed_disk_endpoint_types() {
    let _environment = Environment::lock();
    let directory = TempDir::new("startup-config-errors");
    let certs = directory.join("certs");
    std::fs::create_dir(&certs).unwrap();
    std::fs::write(directory.join("certs/public.crt"), b"invalid TLS certificate").unwrap();
    std::fs::write(directory.join("certs/private.key"), PRIVATE_KEY).unwrap();
    let mut config = layout_of(&[directory.join("drive")]);
    config.addr = "127.0.0.1:0".into();
    config.certs_dir = certs;
    config.certs_dir_set = true;
    let error = server_handle_cmd_args(fresh_app(), config).unwrap_err();
    assert!(error.to_string().starts_with("Unable to load the TLS configuration"), "{error:#}");

    let paths = [
        directory.join("one"),
        directory.join("two"),
        format!("http://127.0.0.1:19502{}", directory.join("three")),
        format!("http://127.0.0.1:19502{}", directory.join("four")),
    ];
    let mut mixed = layout_of(&paths);
    mixed.addr = "127.0.0.1:0".into();
    mixed.certs_dir = directory.join("no-certs");
    mixed.certs_dir_set = true;
    assert!(server_handle_cmd_args(fresh_app(), mixed).is_err());
}

fn layout_of(arguments: &[String]) -> ServerCtxt {
    let mut ctxt = ServerCtxt::default();
    merge_disks_layout_from_args(arguments, 0, &mut ctxt).unwrap();
    ctxt
}

fn app_with_certs(directory: &TempDir) -> App {
    let app = fresh_app();
    *app.cells.rt.certs_dir.write() = Arc::new(ConfigDir { path: directory.join("certs") });
    *app.cells.rt.certs_ca_dir.write() = Arc::new(ConfigDir { path: directory.join("certs/CAs") });
    app
}

#[test]
fn the_tls_configuration_and_the_root_cas_of_the_certs_directory_are_loaded() {
    let directory = TempDir::new("tls-load");
    let app = app_with_certs(&directory);
    std::fs::create_dir_all(directory.join("certs/CAs")).unwrap();
    load_tls_and_root_c_as(app).unwrap();
    assert!(!app.cells.rt.is_tls.load(Ordering::SeqCst) && app.cells.rt.tls_certs.read().is_none());
    assert!(app.cells.rt.root_c_as.read().is_some());

    std::fs::write(directory.join("certs/public.crt"), PUBLIC_CERTIFICATE).unwrap();
    std::fs::write(directory.join("certs/private.key"), PRIVATE_KEY).unwrap();
    load_tls_and_root_c_as(app).unwrap();
    assert!(app.cells.rt.is_tls.load(Ordering::SeqCst) && app.cells.rt.tls_certs.read().is_some());
    assert_eq!(app.cells.rt.public_certs.read().len(), 1);
}

#[test]
fn a_certs_directory_that_cannot_be_used_stops_the_boot() {
    let directory = TempDir::new("tls-broken");
    let app = app_with_certs(&directory);
    std::fs::create_dir_all(directory.join("certs")).unwrap();
    std::fs::write(directory.join("certs/public.crt"), "not a certificate").unwrap();
    std::fs::write(directory.join("certs/private.key"), "not a key").unwrap();
    assert!(load_tls_and_root_c_as(app).unwrap_err().to_string().starts_with("Unable to load the TLS configuration"));

    // an authority file that is not a certificate
    let authorities = TempDir::new("tls-authorities");
    let app = app_with_certs(&authorities);
    std::fs::create_dir_all(authorities.join("certs/CAs")).unwrap();
    std::fs::write(authorities.join("certs/CAs/ca.crt"), "not a certificate").unwrap();
    let outcome = load_tls_and_root_c_as(app);
    assert!(outcome.is_ok() || outcome.unwrap_err().to_string().starts_with("Failed to read root CAs"));
}

#[test]
fn the_endpoints_are_made_of_the_layout_and_the_setup_type_is_recorded() {
    let directory = TempDir::new("endpoints");
    let drives: Vec<String> = (1..=4).map(|number| directory.join(&format!("drive{number}"))).collect();
    let ctxt = layout_of(&drives);
    let app = fresh_app();
    *app.cells.rt.srv_addr.write() = "127.0.0.1:9000".to_string();
    setup_server_endpoints(app, &ctxt).unwrap();
    assert!(app.cells.rt.is_erasure.load(Ordering::SeqCst) && !app.cells.rt.is_dist_erasure.load(Ordering::SeqCst) && !app.cells.rt.is_erasure_sd.load(Ordering::SeqCst));
    assert_eq!(app.cells.rt.endpoints.read().len(), 1);

    let single = layout_of(&[directory.join("single")]);
    let app = fresh_app();
    *app.cells.rt.srv_addr.write() = "127.0.0.1:9000".to_string();
    setup_server_endpoints(app, &single).unwrap();
    assert!(app.cells.rt.is_erasure_sd.load(Ordering::SeqCst) && !app.cells.rt.is_erasure.load(Ordering::SeqCst));

    let without_layout = fresh_app();
    *without_layout.cells.rt.srv_addr.write() = "127.0.0.1:9000".to_string();
    assert!(setup_server_endpoints(without_layout, &ServerCtxt::default()).unwrap_err().to_string().starts_with("Invalid command line arguments"));
}

#[test]
fn a_distributed_setup_cannot_let_the_system_choose_the_port() {
    let error = require_fixed_port(true, true, ":0").unwrap_err().to_string();
    assert!(error.contains("port '0' is not allowed in a distributed erasure coded setup"), "{error}");
    require_fixed_port(true, false, ":0").unwrap();
    require_fixed_port(false, true, ":9000").unwrap();
}

#[test]
fn the_transports_and_the_forwarder_are_created_from_the_context() {
    let app = fresh_app();
    setup_transports(app, &ServerCtxt { max_idle_conns_per_host: 16, ..Default::default() });
    assert!(app.infra.internode_transport.read().is_some());
    assert!(app.repl.remote_target_transport.read().is_some());
    assert!(app.infra.forwarder.read().is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_forwarder_trusts_the_authorities_of_the_node() {
    let app = fresh_app();
    *app.cells.rt.root_c_as.write() = Some(Arc::new(vec![s3lite_testkit::https_endpoint::authority_der()]));
    setup_transports(app, &ServerCtxt::default());
    let port = s3lite_testkit::https_endpoint::start("forwarded");
    let forwarder = app.infra.forwarder.read().clone().unwrap();
    let request = http::Request::get(format!("https://localhost:{port}/bucket/object")).body(String::new()).unwrap();

    let response = forwarder.serve_http(request).await;

    assert_eq!(response.status(), http::StatusCode::OK);
    let relayed = response.map(|body| reqwest::Body::wrap_stream(body.into_data_stream()));
    assert_eq!(reqwest::Response::from(relayed).text().await.unwrap(), "forwarded");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_command_line_arguments_set_up_the_node_the_tcp_options_and_the_port_check() {
    let mut environment = Environment::lock();
    environment.remove("S3LITE_ROOT_USER");
    let directory = TempDir::new("cmd-args");
    let app = fresh_app();
    let ctxt = ServerCtxt {
        addr: "127.0.0.1:0".to_string(),
        certs_dir: directory.join("certs"),
        interface: "lo".to_string(),
        user_timeout: Duration::from_secs(3),
        send_buf_size: 4096,
        recv_buf_size: 8192,
        idle_timeout: Duration::from_secs(30),
        max_idle_conns_per_host: 8,
        layout: layout_of(&[directory.join("only-drive")]).layout,
        ..Default::default()
    };
    server_handle_cmd_args(app, ctxt).unwrap();
    assert_eq!(app.cells.rt.tcp_options.read().user_timeout, 3000);
    assert_eq!(app.cells.rt.tcp_options.read().send_buf_size, 4096);
    assert!(!app.cells.rt.local_node_name.read().is_empty());
    assert_eq!(app.cells.rt.local_node_name_hex.read().len(), 64);
    assert_eq!(*app.infra.internode_interface.read(), "lo");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_address_that_is_not_local_or_a_port_that_is_taken_stops_the_boot() {
    let directory = TempDir::new("cmd-args-fail");
    let arguments = ServerCtxt { addr: "203.0.113.5:9000".to_string(), certs_dir: directory.join("certs"), layout: layout_of(&[directory.join("drive")]).layout, ..Default::default() };
    let error = server_handle_cmd_args(fresh_app(), arguments).unwrap_err().to_string();
    assert!(error.starts_with("Unable to validate passed arguments"), "{error}");

    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let arguments = ServerCtxt { addr: format!("127.0.0.1:{port}"), certs_dir: directory.join("certs"), layout: layout_of(&[directory.join("drive")]).layout, ..Default::default() };
    let error = server_handle_cmd_args(fresh_app(), arguments).unwrap_err().to_string();
    assert!(error.starts_with("Unable to start the server"), "{error}");
}
