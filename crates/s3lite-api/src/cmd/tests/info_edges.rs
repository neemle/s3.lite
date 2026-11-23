//! What the info of the server and the health report are made of: the status of the LDAP provider and of the KMS, the
//! certificates of a TLS server, the Kubernetes version, the pools with a healing drive, and the anonymization of the hosts.
use super::admin_support::mark_healing;
use super::server::TestServer;
use crate::admin_types;
use anyhow::anyhow;
use async_trait::async_trait;
use crate::cmd::admin_handlers::{
    HealthCollector, HostAnonymizer, MetricsStream, ReportAnonymizer, fetch_kms_status,
    fetch_lambda_info, fetch_logger_info, get_kubernetes_info, get_tls_info, health_info_frames,
    parse_metrics_params,
};
use crate::cmd::peer_rest_server::reply;
use crate::cmd::rest_kit::admin_stream::Frame;
use s3lite_crypto::internal::crypto::Type;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::cmd::metacache_set::lock;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::hubs::iam::tls;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AppState, AuthPorts, BucketMetadataRegistry, IamStoreSlots, KmsAccess, NotificationTargets,
    PoolDecommissionControl, TierConfigEditing, TlsMaterial, audit, deliver_entry, host, pools,
    target,
};
use s3lite_sysio::disk;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::endpoint::{Endpoint, EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::event::{EventTarget, TargetID};
use crate::internal::kms;
use crate::internal::logger::target::loggertypes as types;
use crate::internal::logger::{self, LogSink};
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_urlkit as url;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

const CA_PEM: &[u8] = include_bytes!("../../../../s3lite-tlskit/tests/fixtures/valid.crt");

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
    let mut without_path = Endpoint::default();
    without_path.url.scheme = "http".to_string();
    without_path.url.host = "node4:9000".to_string();
    hosts.add_endpoint(&without_path, 1, 4);
    assert_eq!(hosts.get("http://node4:9000").map(String::as_str), Some("http://pool1.server4:9000"), "an endpoint without a path has no spelling with one");
    let mut none = HostAnonymizer::default();
    none.add_endpoint(&endpoint("/mnt/drive"), 1, 1);
    assert_eq!(none.get("/mnt/drive"), None, "a drive path has no host to hide");
}

#[test]
fn a_deployment_names_its_servers_by_pool_and_number() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    state.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut pools = EndpointServerPools::default();
    for (first_node, second_node) in [("a", "b"), ("c", "d")] {
        let endpoints = vec![endpoint(&format!("http://{first_node}:9000/d1")), endpoint(&format!("http://{first_node}:9000/d2")), endpoint(&format!("http://{second_node}:9000/d1"))];
        pools.add_entry(PoolEndpoints { endpoints: Endpoints(endpoints), ..Default::default() }).expect("a pool");
    }
    *state.cells.rt.endpoints.write() = pools;
    let hosts = HostAnonymizer::of_deployment(state.host_ports());
    let known: Vec<Option<&str>> = ["a:9000", "b:9000", "c:9000", "d:9000"].iter().map(|host| hosts.get(host).map(String::as_str)).collect();
    assert_eq!(known, [Some("pool1.server1:9000"), Some("pool1.server2:9000"), Some("pool2.server3:9000"), Some("pool2.server4:9000")]);
    let single: &'static AppState = Box::leak(Box::new(AppState::new()));
    *single.cells.rt.local_node_name.write() = "10.0.0.1:9000".to_string();
    *single.cells.rt.srv_endpoint.write() = "http://10.0.0.1:9000".to_string();
    assert_eq!(HostAnonymizer::of_deployment(single.host_ports()).get("10.0.0.1:9000").map(String::as_str), Some("server1"));
    *single.cells.rt.srv_endpoint.write() = "not a url".to_string();
    assert_eq!(HostAnonymizer::of_deployment(single.host_ports()).get("10.0.0.1:9000").map(String::as_str), Some("server1"), "an address that is no URL is left out");
}

#[test]
fn a_command_line_is_anonymized_only_when_asked_and_by_the_kind_of_deployment() {
    let line = "/usr/bin/s3lite server --address :9000 http://node{1...4}.example.com/data{1...4}";
    assert_eq!(anonymizer(false, true, HostAnonymizer::default()).cmd_line(line), line);
    assert_eq!(anonymizer(true, false, HostAnonymizer::default()).cmd_line("run 127.0.0.1:9000 now"), "run server1 now");
    let (prefix, suffix) = (crc32fast::hash(b"http://node"), crc32fast::hash(b".example.com"));
    let open_brace = "/usr/bin/s3lite server http://node{1...4.example.com/data";
    assert!(anonymizer(true, true, HostAnonymizer::default()).cmd_line(open_brace).starts_with("/usr/bin/s3lite server "), "a brace without its mate is no ellipses");
    let no_prefix = anonymizer(true, true, HostAnonymizer::default()).cmd_line("/usr/bin/s3lite server {1...4}/data{1...4}");
    assert_eq!(no_prefix, "/usr/bin/s3lite server {1...4}/data{1...4}", "nothing to hash in a pool without server names");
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
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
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
    assert!(get_tls_info(state.host_ports()).certs.is_empty());
    state.cells.rt.is_tls.store(true, std::sync::atomic::Ordering::SeqCst);
    *state.cells.rt.public_certs.write() = vec![vec![1, 2, 3], der_of(CA_PEM)];
    let tls = get_tls_info(state.host_ports());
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
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS")));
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

/// A log target that answers or not.
struct Sink {
    name: &'static str,
    endpoint: &'static str,
    online: bool,
}

#[async_trait::async_trait]
impl LogSink for Sink {
    fn string(&self) -> String {
        self.name.to_string()
    }

    fn endpoint(&self) -> String {
        self.endpoint.to_string()
    }

    fn stats(&self) -> types::TargetStats {
        types::TargetStats::default()
    }

    async fn initialize(&self, _ctx: &Ctx) -> anyhow::Result<()> {
        Ok(())
    }

    fn is_online(&self, _ctx: &Ctx) -> bool {
        self.online
    }

    fn cancel(&self) {}

    fn deliver_entry(&self, _ctx: &Ctx, _entry: &dyn std::any::Any) -> anyhow::Result<()> {
        Ok(())
    }

    fn type_(&self) -> types::TargetType {
        types::TARGET_HTTP
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// An event target that is active, not active or cannot say.
struct Notifier {
    id: &'static str,
    active: Option<bool>,
}

impl EventTarget for Notifier {
    fn id(&self) -> TargetID {
        TargetID { id: self.id.to_string(), name: "webhook".to_string() }
    }

    fn is_active(&self) -> anyhow::Result<bool> {
        self.active.ok_or_else(|| anyhow::anyhow!("unreachable"))
    }

    fn save(&self, _event: crate::internal::event::Event) -> anyhow::Result<()> {
        Ok(())
    }

    fn send_from_store(&self, _key: crate::internal::store::Key) -> anyhow::Result<()> {
        Ok(())
    }

    fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn store(&self) -> Option<&dyn crate::internal::store::Store<crate::internal::event::Event>> {
        None
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_log_targets_with_an_endpoint_are_listed_with_their_status() {
    let ctx = Ctx::background();
    let sinks: Vec<Arc<dyn LogSink>> = vec![Arc::new(Sink { name: "listed-up", endpoint: "http://up", online: true }), Arc::new(Sink { name: "listed-down", endpoint: "http://down", online: false }), Arc::new(Sink { name: "listed-none", endpoint: "", online: true })];
    for sink in &sinks {
        logger::SYSTEM_TARGETS.add_if_absent(sink.clone());
        logger::AUDIT_TARGETS.add_if_absent(sink.clone());
    }
    let (system, audit) = fetch_logger_info(&ctx).await;
    logger::SYSTEM_TARGETS.mu.write().retain(|target| !target.string().starts_with("listed-"));
    logger::AUDIT_TARGETS.mu.write().retain(|target| !target.string().starts_with("listed-"));
    let status_of = |name: &str, entries: Vec<&std::collections::HashMap<String, admin_types::Status>>| entries.into_iter().find_map(|entry| entry.get(name).map(|status| status.status.clone()));
    assert_eq!(status_of("listed-up", system.iter().collect()).as_deref(), Some("online"));
    assert_eq!(status_of("listed-down", system.iter().collect()).as_deref(), Some("offline"));
    assert_eq!(status_of("listed-none", system.iter().collect()), None, "a target without an endpoint is not listed");
    assert_eq!(status_of("listed-up", audit.iter().collect()).as_deref(), Some("online"));
    assert_eq!(status_of("listed-down", audit.iter().collect()).as_deref(), Some("offline"));
    assert_eq!(status_of("listed-none", audit.iter().collect()), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notification_targets_are_listed_by_name_with_their_status() {
    let server = TestServer::start("info-targets").await;
    let targets: Vec<Arc<dyn EventTarget>> = vec![Arc::new(Notifier { id: "1", active: Some(true) }), Arc::new(Notifier { id: "2", active: Some(false) }), Arc::new(Notifier { id: "3", active: None })];
    server.app.notify.event_notifier.target_list().add_entry(targets).expect("targets");
    let listed = fetch_lambda_info(&server.app.notify);
    assert_eq!(listed.len(), 1, "one name: {listed:?}");
    let statuses: std::collections::BTreeMap<String, String> = listed[0]["webhook"].iter().flat_map(|entry| entry.iter().map(|(id, status)| (id.clone(), status.status.clone()))).collect();
    assert_eq!(statuses, [("1", "online"), ("2", "offline"), ("3", "offline")].map(|(id, status)| (id.to_string(), status.to_string())).into_iter().collect());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metrics_of_the_node_are_reported_without_hosts_and_drives_unless_asked() {
    let server = TestServer::start("info-metrics").await;
    let reply = server.get("/api/v1/metrics?n=1").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.json()["final"], true);
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
    for path in ["/api/v1/metrics?n=1", "/api/v1/health-info"] {
        assert_eq!(server.send(server.call("GET", path).as_user("nobody", "nobody-secret-12")).await.status, 403, "{path}");
    }
    assert_eq!(server.get("/api/v1/health-info?deadline=5s&syscpu=true").await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stream_of_the_metrics_ends_with_the_request() {
    let server = TestServer::start("info-metrics-end").await;
    let ctx = Ctx::background().child();
    let mut ticker = tokio::time::interval(Duration::from_secs(3600));
    ticker.tick().await;
    let params = parse_metrics_params(|_| String::new());
    let stream = MetricsStream { app: server.app, ctx: ctx.clone(), params, ticker, left: 3, first: false };
    ctx.cancel();
    assert!(stream.next().await.is_none());
}

#[test]
fn the_health_stream_sends_a_space_while_it_has_nothing_to_say() {
    use crate::cmd::rest_kit::Frame;
    let mut frames = health_info_frames();
    assert_eq!(frames(Frame::Idle).as_deref(), Some(&b" "[..]));
    assert!(frames(Frame::Item(admin_types::HealthInfo::default())).is_some_and(|line| line.ends_with(b"
")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kms_that_does_not_say_its_status_is_left_out_of_the_info() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert!(fetch_kms_status(state.host_ports(), &Ctx::background()).await.is_empty(), "no KMS");
    let server = TestServer::start("info-kms-down").await;
    let mut broken = kms::new_builtin("alpha", &[7u8; 32]).expect("the built-in KMS");
    broken.conn = Box::new(DownKms);
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*broken));
    assert!(fetch_kms_status(server.app.host_ports(), &Ctx::background()).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_an_object_layer_is_initializing_and_one_with_a_broken_storage_reports_the_errors() {
    use super::faulty_objects::FaultyObjects;
    let server = TestServer::start("info-states").await;
    let objects = FaultyObjects::install(server.app);
    objects.fail("get_object_n_info");
    let info = server.get("/api/v1/info").await.json();
    assert!(info["buckets"]["error"].as_str().is_some_and(|error| !error.is_empty()), "{info}");
    let written = reports(&server, "minioconfig=true", None).await;
    assert!(written.last().is_some_and(|report| !report.srv.config.error.is_empty()), "the configuration that cannot be read is reported");
    *server.app.infra.objects.write() = None;
    let initializing = server.get("/api/v1/info").await.json();
    assert_eq!(initializing["mode"], "initializing", "{initializing}");
}

/// A KMS that does not answer.
struct DownKms;

#[async_trait::async_trait]
impl kms::Conn for DownKms {
    async fn version(&self) -> anyhow::Result<String> {
        Err(anyhow::anyhow!("down"))
    }

    async fn ap_is(&self) -> anyhow::Result<Vec<admin_types::KMSAPI>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn status(&self) -> anyhow::Result<std::collections::HashMap<String, admin_types::ItemState>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn create_key(&self, _request: &kms::CreateKeyRequest) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("down"))
    }

    async fn list_keys(&self, _request: &kms::ListRequest) -> anyhow::Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        Err(anyhow::anyhow!("down"))
    }

    async fn generate_key(&self, _request: &kms::GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        Err(anyhow::anyhow!("down"))
    }

    async fn decrypt(&self, _request: &kms::DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn mac(&self, _request: &kms::MACRequest) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("down"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_health_report_waits_for_its_lock_and_the_usage_needs_the_storage() {
    use super::faulty_objects::FaultyObjects;
    let server = TestServer::start("info-lock").await;
    let objects = server.objects();
    let lock = objects.new_ns_lock(objects.sys_dirs().meta(), &["health-check-in-progress"]);
    let held = lock.get_lock(&Ctx::background(), &server.app.infra.operation_timeout).await.expect("the lock is free");
    let waiting = server.get("/api/v1/health-info?deadline=1s").await;
    lock.unlock_exclusive(held);
    assert_eq!(waiting.status / 100, 5, "{}", waiting.text());
    let faulty = FaultyObjects::install(server.app);
    faulty.fail("get_object_n_info");
    faulty.fail("get_object_info");
    let usage = server.get("/api/v1/usage").await;
    assert_eq!(usage.status / 100, 5, "{}", usage.text());
}
