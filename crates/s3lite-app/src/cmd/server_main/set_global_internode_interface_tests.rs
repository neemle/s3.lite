use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_api::internal::config;
use s3lite_api::pkg::env;
use crate::testkit::Environment;
use std::sync::atomic::Ordering;
use sha2::{Digest, Sha256};
use s3lite_api::internal::config::notify;
use s3lite_api::internal::handlers;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::ioutil as xioutil;
use s3lite_api::internal::logger;
use s3lite_api::pkg::certs;
use crate::testkit::{fresh_app, TempDir};
use s3lite_time::Timestamp;
use std::io::Write as _;
use s3lite_api::s3_client::pkg::set;
use std::future::Future;
use anyhow::anyhow;
use crate::testkit::{RecordedExits};
use std::time::Duration;
use s3lite_types::cmd::EndpointCtx;
use s3lite_types::reloc::layout::PoolDisksLayout;
use crate::cmd::StartArgs;
use std::io::Write;
use std::sync::Arc;
use crate::cmd::App;
use crate::cmd::server_main::initialize_server::interface_of_ip;
use crate::cmd::server_main::initialize_server::local_node_ip;
use super::*;
use crate::testkit::{};

fn sorted(mut addresses: Vec<String>) -> Vec<String> {
    addresses.sort();
    addresses
}

fn texts(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

#[test]
fn a_host_and_a_port_are_joined_with_brackets_around_an_ipv6_host() {
    assert_eq!(net_join_host_port("10.0.0.1", "9000"), "10.0.0.1:9000");
    assert_eq!(net_join_host_port("::1", "9000"), "[::1]:9000");
}

#[test]
fn the_listen_addresses_are_the_loopbacks_and_the_resolved_host_without_duplicates() {
    let loopbacks = texts(&["127.0.0.1", "::1"]);
    assert_eq!(sorted(listen_addresses(&loopbacks, "9000", ":9000", None)), texts(&["127.0.0.1:9000", ":9000", "[::1]:9000"]), "no host: the address as given");
    let resolved = texts(&["127.0.0.1", "10.0.0.5"]);
    assert_eq!(
        sorted(listen_addresses(&loopbacks, "9000", "node1:9000", Some(&resolved))),
        texts(&["10.0.0.5:9000", "127.0.0.1:9000", "[::1]:9000"]),
        "the loopback that the host resolves to is listed once"
    );
}

fn app_serving(address: &str) -> App {
    let app = fresh_app();
    let (_, port) = must_split_host_port(address);
    *app.cells.rt.srv_addr.write() = address.to_string();
    *app.cells.rt.srv_port.write() = port;
    app
}

// the lookups of the server block on the runtime of the test: it has to be a multi-threaded one
#[tokio::test(flavor = "multi_thread")]
async fn the_server_listens_on_the_loopbacks_and_on_what_its_host_resolves_to() {
    let addresses = get_server_listen_addrs(app_serving("127.0.0.1:9123"));
    assert!(addresses.contains(&"127.0.0.1:9123".to_string()) && addresses.contains(&"[::1]:9123".to_string()), "{addresses:?}");

    let addresses = get_server_listen_addrs(app_serving("host-that-does-not-exist.invalid:9123"));
    assert!(addresses.contains(&"host-that-does-not-exist.invalid:9123".to_string()), "a host that does not resolve is left to fail later: {addresses:?}");
}

// the lookups of the server block on the runtime of the test: it has to be a multi-threaded one
#[tokio::test(flavor = "multi_thread")]
async fn the_ip_of_the_local_node_is_its_host_an_address_a_resolved_name_or_the_loopback() {
    let app = fresh_app();
    for (node, expected) in [(":9000", "127.0.0.1"), ("10.1.2.3:9000", "10.1.2.3"), ("localhost:9000", "127.0.0.1"), ("host-that-does-not-exist.invalid:9000", "127.0.0.1")] {
        *app.cells.rt.local_node_name.write() = node.to_string();
        let ip = local_node_ip(app);
        assert!(ip == expected || (node == "localhost:9000" && ip == "::1"), "{node}: {ip}");
    }
}

#[test]
fn the_interface_of_the_internode_traffic_is_the_one_asked_for_or_the_one_that_has_the_ip_of_the_node() {
    let app = fresh_app();
    set_global_internode_interface(app, "eth7");
    assert_eq!(*app.infra.internode_interface.read(), "eth7");
    set_global_internode_interface(app, "other");
    assert_eq!(*app.infra.internode_interface.read(), "eth7", "the interface is chosen once");

    let by_address = fresh_app();
    *by_address.cells.rt.local_node_name.write() = "127.0.0.1:9000".to_string();
    set_global_internode_interface(by_address, "");
    assert!(!by_address.infra.internode_interface.read().is_empty(), "the loopback interface has the address 127.0.0.1");

    assert_eq!(interface_of_ip("203.0.113.77"), None);
}

#[test]
fn the_standard_error_is_a_log_output_that_cannot_fail_to_close() {
    let stderr = OsStderr;
    stderr.write_from(b"").unwrap();
    assert!(stderr.close().is_ok());
    let mut writer = WriteCloserWriter(Arc::new(OsStderr));
    assert_eq!(writer.write(b"").unwrap(), 0);
    writer.flush().unwrap();
}

fn log_arguments(directory: &TempDir, prefix: Option<&str>) -> StartArgs {
    StartArgs {
        log_dir: directory.join("logs"),
        log_size: 1 << 20,
        log_prefix: prefix.map(str::to_string),
        log_compress: false,
        ..Default::default()
    }
}

#[test]
fn without_a_log_directory_the_log_goes_to_standard_error() {
    let output = initialize_log_rotate(&StartArgs::default()).unwrap();
    output.write_from(b"").unwrap();
    assert!(output.close().is_ok());
}

#[test]
fn a_log_directory_receives_rotating_files_named_with_the_prefix() {
    let directory = TempDir::new("logs");
    let output = initialize_log_rotate(&log_arguments(&directory, Some("server"))).unwrap();
    output.write_from(b"first line\n").unwrap();
    output.close().unwrap();
    let names: Vec<String> = std::fs::read_dir(directory.join("logs")).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().to_string()).collect();
    assert!(names.iter().any(|name| name.starts_with("server-") && name.ends_with(".log")), "{names:?}");
}

#[test]
fn a_log_directory_that_cannot_be_used_is_an_error() {
    let directory = TempDir::new("logs-blocked");
    let blocked = directory.join("blocked");
    std::fs::File::create(&blocked).unwrap().write_all(b"a file where the directory should be").unwrap();
    let arguments = StartArgs { log_dir: format!("{blocked}/inside"), log_size: 1024, ..Default::default() };
    assert!(initialize_log_rotate(&arguments).is_err());
}
