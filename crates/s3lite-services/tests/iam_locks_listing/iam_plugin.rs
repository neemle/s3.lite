//! An authorization plugin decides instead of the local policies: its answers, its failures, and what IAM stores while one
//! is configured.
use crate::common::{ctx, get_object, put_object, user_request};
use s3lite_iam::{IAMSys, IamStoreSlots, new_iam_sys_with};
use s3lite_ports::hubs::iam::{
    CredentialLookup, IamLifecycle, RequestAuthorizer, TemporaryCredentials, UserAdministration,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::credentials;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AuthCtx, BucketMetadataRegistry, BucketPolicyQueries, BucketQuotaQueries, iam};
use s3lite_service_core::cmd::hub_ports::{PoolDecommissionControl, SiteReplicationStartup, TierConfigReloading};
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
use crate::server::{Setup, TestServer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// What the plugin answers to every request.
struct Answer {
    status: u16,
    body: &'static str,
}

/// A plugin endpoint in the test process: it reads a request and answers with the current answer.
struct PluginServer {
    address: std::net::SocketAddr,
    deny: Arc<AtomicBool>,
    requests: Arc<AtomicUsize>,
    broken: Arc<parking_lot::Mutex<Option<Answer>>>,
}

/// Whether the bytes received so far hold a whole request: the head and the body it announces.
fn request_complete(received: &[u8]) -> bool {
    let text = String::from_utf8_lossy(received).to_string();
    let Some(end) = text.find("\r\n\r\n") else { return false };
    let announced = text.to_ascii_lowercase().lines().find_map(|line| line.strip_prefix("content-length:").map(|value| value.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
    received.len() >= end + 4 + announced
}

/// Reads one whole request; false when the connection ended before it was complete.
async fn read_whole_request(stream: &mut tokio::net::TcpStream) -> bool {
    let mut received = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let Ok(read) = stream.read(&mut chunk).await else { return false };
        if read == 0 {
            return false;
        }
        received.extend_from_slice(&chunk[..read]);
        if request_complete(&received) {
            return true;
        }
    }
}

/// Accepts connections until the listener fails and answers each on a task of its own.
async fn answer_connections(listener: tokio::net::TcpListener, deny: Arc<AtomicBool>, requests: Arc<AtomicUsize>, broken: Arc<parking_lot::Mutex<Option<Answer>>>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else { return };
        tokio::spawn(answer_connection(stream, deny.clone(), requests.clone(), broken.clone()));
    }
}

/// Answers the one request of a connection: the decision of the plugin, or the broken answer when one is set.
async fn answer_connection(mut stream: tokio::net::TcpStream, deny: Arc<AtomicBool>, requests: Arc<AtomicUsize>, broken: Arc<parking_lot::Mutex<Option<Answer>>>) {
    if !read_whole_request(&mut stream).await {
        return;
    }
    requests.fetch_add(1, Ordering::SeqCst);
    let (status, body) = match broken.lock().as_ref() {
        Some(answer) => (answer.status, answer.body.to_string()),
        None => (200, format!("{{\"result\":{{\"allow\":{}}}}}", !deny.load(Ordering::SeqCst))),
    };
    let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
    let _ = stream.write_all(reply.as_bytes()).await;
}

impl PluginServer {
    async fn start() -> PluginServer {
        PluginServer::start_on("127.0.0.1:0").await
    }

    async fn start_on(bind: &str) -> PluginServer {
        let listener = tokio::net::TcpListener::bind(bind).await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = PluginServer { address, deny: Arc::new(AtomicBool::new(false)), requests: Arc::new(AtomicUsize::new(0)), broken: Arc::new(parking_lot::Mutex::new(None)) };
        let (deny, requests, broken) = (server.deny.clone(), server.requests.clone(), server.broken.clone());
        tokio::spawn(answer_connections(listener, deny, requests, broken));
        server
    }

    fn config_line(&self) -> String {
        format!("policy_plugin url=http://{}", self.address)
    }
}

async fn server_with_plugin(tag: &str, plugin: &PluginServer) -> TestServer {
    TestServer::start_with(tag, Setup { pools: 1, config_lines: vec![plugin.config_line()], ..Default::default() }).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_plugin_decides_every_request_and_a_failing_plugin_denies() {
    let plugin = PluginServer::start().await;
    let server = server_with_plugin("plugin-decides", &plugin).await;
    let iam = server.iam();
    let before = plugin.requests.load(Ordering::SeqCst);

    assert!(iam.is_allowed(get_object("anyone", "data", "x")).await, "the plugin allows");
    let owner = s3lite_services::pkg::policy::Args { is_owner: true, ..get_object("root", "data", "x") };
    assert!(iam.is_allowed(owner).await);
    assert!(plugin.requests.load(Ordering::SeqCst) >= before + 2, "the plugin was asked, owner or not");
    plugin.deny.store(true, Ordering::SeqCst);
    assert!(!iam.is_allowed(get_object("anyone", "data", "x")).await, "the plugin denies");
    plugin.deny.store(false, Ordering::SeqCst);

    *plugin.broken.lock() = Some(Answer { status: 500, body: "boom" });
    assert!(!iam.is_allowed(put_object("anyone", "data", "x")).await, "a plugin that fails denies");
    *plugin.broken.lock() = Some(Answer { status: 200, body: "not json" });
    assert!(!iam.is_allowed(put_object("anyone", "data", "x")).await, "an answer without a decision denies");
    *plugin.broken.lock() = Some(Answer { status: 200, body: "{\"result\":\"maybe\"}" });
    assert!(!iam.is_allowed(put_object("anyone", "data", "x")).await);
    *plugin.broken.lock() = Some(Answer { status: 200, body: "{\"result\":true}" });
    assert!(iam.is_allowed(put_object("anyone", "data", "x")).await, "a plain boolean is a decision too");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_needs_no_existing_policy_while_a_plugin_decides() {
    let plugin = PluginServer::start().await;
    let server = server_with_plugin("plugin-sts", &plugin).await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    let credentials = crate::iam_accounts::temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx(), &credentials.access_key, credentials.clone(), "no-such-policy").await.unwrap();
    assert!(iam.get_user(&ctx(), &credentials.access_key).await.1, "the policy name was ignored: the plugin decides");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_that_cannot_be_reached_denies_everything() {
    let server = TestServer::start("plugin-unreachable").await;
    let reserved = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = reserved.local_addr().unwrap();
    drop(reserved);
    crate::server::apply_config_lines(server.app, &[format!("policy_plugin url=http://{address}")]);
    let iam = Arc::new(new_iam_sys_with(AuthCtx::of(server.app)));
    IAMSys::initialize(&iam, &ctx(), server.objects(), None, std::time::Duration::from_secs(3600)).await;
    assert!(!iam.is_allowed(get_object("anyone", "data", "x")).await, "nobody answers, nobody is allowed");
}
