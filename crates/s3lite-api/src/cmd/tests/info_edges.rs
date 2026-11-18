//! What the info of the server and the health report are made of: the status of the LDAP provider and of the KMS, the
//! certificates of a TLS server, the Kubernetes version, the pools with a healing drive, and the anonymization of the hosts.
use super::admin_support::mark_healing;
use super::server::TestServer;
use crate::admin_types;
use crate::cmd::*;
use crate::internal::kms;
use crate::pkg::net as xnet;
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_urlkit as url;
use std::sync::Arc;
use tokio::sync::mpsc;

const CA_PEM: &[u8] = include_bytes!("../../../../s3lite-tlskit/tests/fixtures/ca1.pem");

fn der_of(pem: &[u8]) -> Vec<u8> {
    use base64::Engine;
    let text = String::from_utf8_lossy(pem);
    let body: String = text.lines().filter(|line| !line.starts_with("-----")).collect();
    base64::engine::general_purpose::STANDARD.decode(body).expect("a PEM certificate")
}

fn endpoint(arg: &str) -> Endpoint {
    new_endpoint(arg).expect(arg)
}

fn anonymizer(strict: bool, distributed: bool, hosts: HostAnonymizer) -> ReportAnonymizer {
    ReportAnonymizer { strict, hosts, distributed, local_node_name: "127.0.0.1:9000".to_string() }
}

/// The reports a health collector writes for the query, in order.
async fn reports(server: &TestServer, query: &str, kubernetes: Option<String>) -> Vec<admin_types::HealthInfo> {
    let (stream, mut receiver) = mpsc::channel(1);
    let query = url::parse_query(query).expect("a query");
    let collector = HealthCollector {
        app: server.app,
        ctx: Ctx::background().child(),
        object_api: server.objects(),
        anonymizer: ReportAnonymizer::new(server.app, &query),
        query,
        local_node_name: "127.0.0.1:9000".to_string(),
        info: admin_types::HealthInfo::default(),
        stream,
        kubernetes,
    };
    tokio::spawn(collector.run());
    let mut written = Vec::new();
    while let Some(report) = receiver.recv().await {
        written.push(report);
    }
    written
}

#[test]
fn the_names_of_a_deployment_stand_for_every_spelling_of_an_endpoint() {
    let mut hosts = HostAnonymizer::default();
    hosts.add_endpoint(&endpoint("http://node1:9000/data1"), 1, 1);
    hosts.add_endpoint(&endpoint("http://node1:9000/data1"), 2, 9);
    hosts.add_endpoint(&endpoint("http://node2/data"), 1, 2);
    for (spelling, anonymized) in [("node1", "pool1.server1"), ("node1:9000", "pool1.server1:9000"), ("http://node1:9000", "pool1.server1:9000"), ("node1:9000/data1", "pool1.server1:9000/data1"), ("http://node1:9000/data1", "http://pool1.server1:9000/data1"), ("node2", "pool1.server2"), ("http://node2/data", "http://pool1.server2/data")] {
        assert_eq!(hosts.get(spelling).map(String::as_str), Some(anonymized), "{spelling}");
    }
    assert_eq!(hosts.get("node3"), None);
    let mut none = HostAnonymizer::default();
    none.add_endpoint(&endpoint("/mnt/drive"), 1, 1);
    assert_eq!(none.get("/mnt/drive"), None, "a drive path has no host to hide");
}

#[test]
fn a_deployment_names_its_servers_by_pool_and_number() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    state.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut pools = EndpointServerPools::default();
    for (first_node, second_node) in [("a", "b"), ("c", "d")] {
        let endpoints = vec![endpoint(&format!("http://{first_node}:9000/d1")), endpoint(&format!("http://{first_node}:9000/d2")), endpoint(&format!("http://{second_node}:9000/d1"))];
        pools.add_entry(PoolEndpoints { endpoints: Endpoints(endpoints), ..Default::default() }).expect("a pool");
    }
    *state.rt.endpoints.write() = pools;
    let hosts = HostAnonymizer::of_deployment(state);
    let known: Vec<Option<&str>> = ["a:9000", "b:9000", "c:9000", "d:9000"].iter().map(|host| hosts.get(host).map(String::as_str)).collect();
    assert_eq!(known, [Some("pool1.server1:9000"), Some("pool1.server2:9000"), Some("pool2.server3:9000"), Some("pool2.server4:9000")]);
    let single: &'static AppState = Box::leak(Box::new(AppState::new()));
    *single.rt.local_node_name.write() = "10.0.0.1:9000".to_string();
    *single.rt.srv_endpoint.write() = "http://10.0.0.1:9000".to_string();
    assert_eq!(HostAnonymizer::of_deployment(single).get("10.0.0.1:9000").map(String::as_str), Some("server1"));
    *single.rt.srv_endpoint.write() = "not a url".to_string();
    assert_eq!(HostAnonymizer::of_deployment(single).get("10.0.0.1:9000").map(String::as_str), Some("server1"), "an address that is no URL is left out");
}

#[test]
fn a_command_line_is_anonymized_only_when_asked_and_by_the_kind_of_deployment() {
    let line = "/usr/bin/s3lite server --address :9000 http://node{1...4}.example.com/data{1...4}";
    assert_eq!(anonymizer(false, true, HostAnonymizer::default()).cmd_line(line), line);
    assert_eq!(anonymizer(true, false, HostAnonymizer::default()).cmd_line("run 127.0.0.1:9000 now"), "run server1 now");
    let (prefix, suffix) = (crc32fast::hash(b"http://node"), crc32fast::hash(b".example.com"));
    assert_eq!(anonymizer(true, true, HostAnonymizer::default()).cmd_line(line), format!("/usr/bin/s3lite server --address :9000 spfx{prefix}{{1...4}}ssfx{suffix}/data{{1...4}}"));
    let mut hosts = HostAnonymizer::default();
    hosts.add_endpoint(&endpoint("http://node1:9000/data"), 1, 1);
    assert_eq!(anonymizer(true, true, hosts).cmd_line("/usr/bin/s3lite server http://node1:9000 /mnt/data"), "/usr/bin/s3lite server pool1.server1:9000 /mnt/data");
}

#[test]
fn a_server_keeps_its_pool_number_when_it_has_one() {
    let properties = |pool_numbers: Vec<i64>| admin_types::ServerProperties { endpoint: "node1:9000".to_string(), pool_numbers, ..Default::default() };
    let mut hosts = HostAnonymizer::default();
    hosts.add_endpoint(&endpoint("http://node1:9000/data"), 1, 1);
    let report = anonymizer(true, true, hosts);
    assert_eq!(report.server(&properties(vec![3])).pool_number, 3);
    assert_eq!(report.server(&properties(vec![1, 2])).pool_number, i64::MAX, "a server of several pools has none");
    assert_eq!(report.server(&properties(vec![])).endpoint, "pool1.server1:9000");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_report_leaves_out_what_the_query_does_not_ask_for() {
    let server = TestServer::start("health-report-empty").await;
    let written = reports(&server, "", None).await;
    assert_eq!(written.len(), 1, "only the first report, with the version and the deployment id");
    assert!(written[0].sys.cpu_info.is_empty() && written[0].sys.partitions.is_empty() && written[0].sys.net_info.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_report_has_a_section_for_every_kind_of_data_asked() {
    let server = TestServer::start("health-report-all").await;
    server.app.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let kinds = "syscpu=true&sysdrivehw=true&sysnet=true&sysosinfo=true&sysmem=true&sysprocess=true&minioconfig=true&syserrors=true&sysservices=true&sysconfig=true&minioinfo=true&anonymize=strict";
    let last = reports(&server, kinds, None).await.pop().expect("a report");
    assert_eq!((last.sys.cpu_info.len(), last.sys.os_info.len(), last.sys.proc_info.len(), last.sys.sys_errs.len()), (1, 1, 1, 1));
    assert!(last.srv.info.tls.is_some() && last.srv.info.metrics.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_report_of_a_pod_says_what_kubernetes_it_runs_on() {
    let server = TestServer::start("health-report-pod").await;
    let version = HttpServer::start(|_, _| Resp::json(200, &serde_json::json!({"major": "1", "minor": "29", "gitVersion": "v1.29.1", "platform": "linux/amd64"})));
    let written = reports(&server, "", Some(format!("{}/version", version.base()))).await;
    let info = &written.last().expect("a report").sys.kubernetes_info;
    assert_eq!((info.major.as_str(), info.git_version.as_str(), info.error.as_str()), ("1", "v1.29.1", ""));
    let ctx = Ctx::background();
    let silent = HttpServer::start(|_, _| Resp::text(200, "no version here"));
    assert!(!get_kubernetes_info(&ctx, &format!("{}/version", silent.base())).await.error.is_empty(), "an answer that is no version");
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    assert!(!get_kubernetes_info(&ctx, &format!("http://{address}/version")).await.error.is_empty(), "nobody answers");
}

#[test]
fn the_certificates_of_a_tls_server_are_summed_up_and_unreadable_ones_left_out() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert!(get_tls_info(state).certs.is_empty());
    state.rt.is_tls.store(true, std::sync::atomic::Ordering::SeqCst);
    *state.rt.public_certs.write() = vec![vec![1, 2, 3], der_of(CA_PEM)];
    let tls = get_tls_info(state);
    assert!(tls.tls_enabled);
    assert_eq!(tls.certs.len(), 1, "the certificate that cannot be read is left out");
    assert!(!tls.certs[0].checksum.is_empty() && !tls.certs[0].signature_algo.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_info_names_the_status_of_the_ldap_provider_and_of_the_kms() {
    let line = |address: &str| {
        format!(
            "identity_ldap server_addr={address} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"(&(objectClass=groupOfNames)(member=%d))\""
        )
    };
    let directory = LdapServer::dir_limited(standard_directory::standard(), 12);
    let server = TestServer::start_configured("info-ldap-online", &[line(&directory.addr())]).await;
    *server.app.cfg.kms.write() = Some(Arc::new(*kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS")));
    let info = server.get("/api/v1/info").await.json();
    assert_eq!(info["services"]["ldap"]["status"], "online", "{info}");
    assert_eq!(info["services"]["kmsStatus"][0]["status"], "online", "{info}");
    // The directory takes a number of connections and then refuses the dials; every call of the info dials once.
    let mut statuses = Vec::new();
    for _ in 0..14 {
        statuses.push(server.get("/api/v1/info").await.json()["services"]["ldap"]["status"].as_str().unwrap_or_default().to_string());
    }
    assert_eq!(statuses.last().map(String::as_str), Some("offline"), "{statuses:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_healing_drive_shows_in_the_pools_of_the_info() {
    let server = TestServer::start("info-healing").await;
    mark_healing(&server, 0).await;
    let info = server.get("/api/v1/info").await;
    assert_eq!(info.status, 200, "{}", info.text());
    let pools = info.json()["pools"].clone();
    assert_eq!(pools["0"]["0"]["healDisks"], 1, "{pools}");
    let storage = server.get("/api/v1/storage").await.json();
    assert_eq!(storage["Disks"].as_array().map(|disks| disks.iter().filter(|disk| disk["healing"] == true).count()), Some(1), "{storage}");
}
