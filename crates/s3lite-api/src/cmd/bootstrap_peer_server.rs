//! PORT OF go-src/cmd/bootstrap-peer-server.go (288 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use s3lite_crypto::internal::crypto::Type;
use s3lite_erasure::env::EngineHost;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::cmd::storage_rest_client::is_network_error;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, AppState, BucketConfigUpdates, BucketEncryptionQueries,
    BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries,
    BucketVersioningQueries, HealingTrackerPersist, HostPorts, LifecycleSysHandle,
    ReplicationStatsReports, ReplicationStatsUpdates, SrDepsPorts, TierConfigEditing,
    bootstrap_trace_msg, envs, host, runtime, verify,
};
use s3lite_types::cmd::{HTTPRangeSpecMethods, endpoint};
use s3lite_types::cmd::endpoint::EndpointServerPools;
use s3lite_types::cmd::subsys_log::boot_log_once_if;
use s3lite_types::prelude::{Error, Result};
use s3lite_xl_storage::cmd::rename;
use s3lite_xl_storage::host::XlStorageHost;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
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
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use std::sync::LazyLock;
use rand::RngExt;
use md5::Digest;
use s3lite_ctx::Ctx;
use crate::pkg::set;
use crate::internal::grid;
use crate::internal::logger;
use crate::pkg::env;
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

// To abstract a node over network.
pub(crate) struct BootstrapRESTServer {
    pub rt: HostPorts<'static>,
}

//go:generate msgp -file=$GOFILE

// ServerSystemConfig - captures information about server configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerSystemConfig {
    #[serde(rename = "NEndpoints")]
    pub n_endpoints: i64,
    #[serde(rename = "CmdLines")]
    pub cmd_lines: Vec<String>,
    #[serde(rename = "MinioEnv")]
    pub srv_env: HashMap<String, String>,
    #[serde(rename = "Checksum")]
    pub checksum: String,
}

// helper for Go's %v formatting of a string slice
fn fmt_slice(items: &[String]) -> String {
    format!("[{}]", items.join(" "))
}

// helper for Go's %s formatting of an error slice
fn fmt_err_slice(items: &[Error]) -> String {
    format!("[{}]", items.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "))
}

impl ServerSystemConfig {
    // Diff - returns error on first difference found in two configs.
    pub fn diff(&self, other: &ServerSystemConfig) -> Result<()> {
        if self.checksum != other.checksum {
            return Err(anyhow!("Expected s3.lite binary checksum: {}, seen: {}", self.checksum, other.checksum));
        }
        if self.n_endpoints != other.n_endpoints {
            return Err(anyhow!("Expected number of endpoints {}, seen {}", self.n_endpoints, other.n_endpoints));
        }
        for (index, cmd_line) in self.cmd_lines.iter().enumerate() {
            // A peer that sends fewer command lines than it has endpoints is a mismatch, not a reason to panic.
            let seen = other.cmd_lines.get(index).map_or("", String::as_str);
            if cmd_line != seen {
                return Err(anyhow!("Expected command line argument {}, seen {}", cmd_line, seen));
            }
        }
        if self.srv_env == other.srv_env {
            return Ok(());
        }
        Err(anyhow!("{}", self.env_difference(other)))
    }

    /// The report of the differences in environment variables.
    fn env_difference(&self, other: &ServerSystemConfig) -> String {
        let mut missing: Vec<String> = Vec::new();
        let mut mismatching: Vec<String> = Vec::new();
        for (name, value) in self.srv_env.iter() {
            match other.srv_env.get(name) {
                None => missing.push(name.clone()),
                Some(other_value) if value != other_value => mismatching.push(name.clone()),
                Some(_) => {}
            }
        }
        let extra: Vec<String> = other.srv_env.keys().filter(|name| !self.srv_env.contains_key(*name)).cloned().collect();
        let mut message = String::from("Expected environment names and values across all servers to be same: ");
        for (kind, names) in [("Missing", &missing), ("Mismatching", &mismatching), ("Extra", &extra)] {
            if !names.is_empty() {
                message += &format!("{kind} environment values: {}. ", fmt_slice(names));
            }
        }
        message.trim().to_string()
    }
}

// skipEnvs lists the variables (primary spelling) that are not compared between the nodes: credentials, per-node settings
// and the variables that only s3.lite knows (a Go peer never sends them, so comparing them would reject every Go peer).
pub static SKIP_ENVS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    let mut names = HashSet::new();
    names.insert("S3LITE_OPTS");
    names.insert("S3LITE_CERT_PASSWD");
    names.insert("S3LITE_SERVER_DEBUG");
    names.insert("S3LITE_DSYNC_TRACE");
    names.insert("S3LITE_ROOT_USER");
    names.insert("S3LITE_ROOT_PASSWORD");
    names.insert("S3LITE_ACCESS_KEY");
    names.insert("S3LITE_SECRET_KEY");
    names.insert("S3LITE_OPERATOR_VERSION");
    names.insert("S3LITE_VSPHERE_PLUGIN_VERSION");
    names.insert("S3LITE_CI_CD");
    names.insert(BOOTSTRAP_GO_CHECKSUM_ENV);
    names.insert(s3lite_kernel::domain::kernel::sysdirs::ENV_SYS_DIR); // travels under its own name, see getServerSystemCfg
    names.insert(s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX); // likewise
    names.insert("S3LITE_S3CLIENT_TRACE");
    names.insert("S3LITE_DEFAULT_BUCKETS");
    names.insert("S3LITE_DEFAULT_ACCESS_KEY");
    names.insert("S3LITE_DEFAULT_SECRET_KEY");
    names
});

/// Adds the settings that all nodes of a cluster must share to the compared environment map (the existing map: no wire
/// change). Each travels only when it differs from the upstream value, so a node with the upstream value stays
/// indistinguishable from an upstream node and any difference between two s3.lite nodes is reported as a mismatch of
/// the variable: `S3LITE_SYS_DIR` (the system directory is the volume name of every inter-node storage call) and
/// `S3LITE_INTERNAL_META_PREFIX` (the prefix of internal metadata keys on disk and in storage calls).
fn add_deployment_settings(env_values: &mut HashMap<String, String>, sys_dirs: &SysDirs, metadata: MetaPrefix) {
    if sys_dirs.meta() != s3lite_kernel::domain::kernel::sysdirs::LEGACY_SYS_DIR {
        env_values.insert(s3lite_kernel::domain::kernel::sysdirs::ENV_SYS_DIR.to_string(), logger::hash_string(sys_dirs.meta()));
    }
    if !metadata.is_upstream() {
        let name = s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX;
        env_values.insert(name.to_string(), logger::hash_string(metadata.lower()));
    }
}

// The compared environment travels with the upstream spelling of the names (`envname::wire_name`): a Go peer
// compares by that name whichever spelling an operator used on a node.
pub fn get_server_system_cfg(endpoints: &EndpointServerPools, sys_dirs: &SysDirs, metadata: MetaPrefix) -> ServerSystemConfig {
    let envs = env::list_all(envname::PRIMARY_PREFIX);
    let mut env_values: HashMap<String, String> = HashMap::with_capacity(envs.len());
    for env_k in envs.iter() {
        // skip certain environment variables as part
        // of the whitelist and could be configured
        // differently on each nodes, update skipEnvs()
        // map if there are such environment values
        if SKIP_ENVS.contains(env_k.as_str()) {
            continue;
        }
        env_values.insert(envname::wire_name(env_k), logger::hash_string(&env::get_value(env_k, "")));
    }
    add_deployment_settings(&mut env_values, sys_dirs, metadata);
    let mut scfg = ServerSystemConfig { n_endpoints: endpoints.n_endpoints() as i64, srv_env: env_values, checksum: BINARY_CHECKSUM.clone(), ..Default::default() };
    let mut cmd_lines: Vec<String> = Vec::new();
    for endpoint in endpoints.iter() {
        cmd_lines.push(endpoint.cmd_line.clone());
    }
    scfg.cmd_lines = cmd_lines;
    scfg
}

impl BootstrapRESTServer {
    pub(crate) fn verify_handler(&self, _params: &mut grid::MSS) -> (ServerSystemConfig, Option<grid::RemoteErr>) {
        (get_server_system_cfg(&self.rt.node.endpoints(), &self.rt.node.sys_dirs(), self.rt.node.meta_prefix()), None)
    }
}

pub(crate) static SERVER_VERIFY_HANDLER: LazyLock<grid::SingleHandler<grid::MSS, ServerSystemConfig>> = LazyLock::new(|| {
    grid::new_single_handler::<grid::MSS, ServerSystemConfig>(
        grid::HANDLER_SERVER_VERIFY,
        Arc::new(grid::new_mss),
        Arc::new(ServerSystemConfig::default),
    )
});

// registerBootstrapRESTHandlers - register bootstrap rest router.
pub(crate) fn register_bootstrap_rest_handlers(runtime: HostPorts<'static>, gm: &grid::Manager) {
    let server = Arc::new(BootstrapRESTServer { rt: runtime });
    logger::fatal_if(
        SERVER_VERIFY_HANDLER.register_handler(gm, Arc::new(move |parameters: &mut grid::MSS| server.verify_handler(parameters)), &[]),
        "unable to register handler", &[],
    );
}

// client to talk to bootstrap NEndpoints.
pub(crate) struct BootstrapRESTClient {
    pub grid_conn: Arc<grid::Connection>,
}

impl BootstrapRESTClient {
    // Verify function verifies the server config.
    pub async fn verify(&self, app: &AppState, ctx: &Ctx, src_cfg: &ServerSystemConfig) -> Result<()> {
        if app.infra.object_layer().is_some() {
            return Ok(());
        }

        let recv_cfg = SERVER_VERIFY_HANDLER
            .call(ctx.clone(), Some(&*self.grid_conn as &dyn grid::Requester), grid::new_mss())
            .await?;
        // We do not need the response after returning.
        let res = src_cfg.diff(&recv_cfg);
        SERVER_VERIFY_HANDLER.put_response(recv_cfg);
        res
    }

    // Stringer provides a canonicalized representation of node.
    pub fn string(&self) -> String {
        self.grid_conn.string()
    }
}

impl std::fmt::Display for BootstrapRESTClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// bootstrapGoChecksumEnv declares a MIXED Go/Rust deployment. s3.lite compares the MD5 of the executable between all
// nodes (ServerSystemConfig.Checksum, see Diff) and a Rust binary can never have the MD5 of the Go binary, so without
// a policy no Go node would accept a Rust node and the other way round (as soon as a node has no peer of its own
// implementation: Go needs len(peers)/2 verified peers). The operator declares the MD5 of the Go binary the deployment
// is rolled over from (`md5sum $(which s3.lite)`): a Rust node then reports and expects exactly that checksum, i.e. it
// is treated as "the same build" by the Go nodes (which compare against their own MD5) and by the other Rust nodes.
// Everything else Diff compares (number of endpoints, endpoint command lines, environment) stays enforced.
// Not set: the real MD5 of this executable is used, as in Go. The variable is listed in skipEnvs: the compared environment
// is every variable of the family, and a variable that no Go peer has made a Rust node report an extra entry (found by the
// 4 node mixed run: every Go peer was then rejected with "Missing environment values").
pub const BOOTSTRAP_GO_CHECKSUM_ENV: &str = "S3LITE_BOOTSTRAP_GO_CHECKSUM";

pub(crate) static BINARY_CHECKSUM: LazyLock<String> = LazyLock::new(|| declared_binary_checksum().unwrap_or_else(get_binary_checksum));

// declaredBinaryChecksum returns the MD5 declared by bootstrapGoChecksumEnv (32 hex digits, lower-cased) or None.
pub fn declared_binary_checksum() -> Option<String> {
    declared_checksum_of(&std::env::var(BOOTSTRAP_GO_CHECKSUM_ENV).ok()?)
}

// The checksum a declaration names: 32 hex digits, lower-cased; a declaration that is none of that is logged and ignored.
pub(crate) fn declared_checksum_of(raw: &str) -> Option<String> {
    let checksum = raw.trim().to_ascii_lowercase();
    if checksum.is_empty() {
        return None;
    }
    if checksum.len() != 32 || !checksum.bytes().all(|character| character.is_ascii_hexdigit()) {
        logger::error(&format!("{} must be the 32 hex digit MD5 of the Go binary, ignoring {:?}", BOOTSTRAP_GO_CHECKSUM_ENV, checksum), &[]);
        return None;
    }
    logger::info(&format!("{} is set: reporting the declared binary checksum {} to peers (mixed Go/Rust deployment)", BOOTSTRAP_GO_CHECKSUM_ENV, checksum), &[]);
    Some(checksum)
}

/// The checksum of the running executable. An executable that cannot be found has the checksum of a file that cannot be read.
pub(crate) fn get_binary_checksum() -> String {
    binary_checksum_of(&std::env::current_exe().unwrap_or_default())
}

/// The MD5 of the file as lower case hex; a file that cannot be read gives 32 zeros and a line in the log.
pub(crate) fn binary_checksum_of(path: &std::path::Path) -> String {
    const UNREADABLE: &str = "00000000000000000000000000000000";
    let mut binary = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) => {
            logger::error(&format!("Calculating checksum failed: {}", err), &[]);
            return UNREADABLE.to_string();
        }
    };
    let mut digest = md5::Md5::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        match std::io::Read::read(&mut binary, &mut chunk) {
            Ok(0) => return hex::encode(digest.finalize()),
            Ok(count) => md5::Digest::update(&mut digest, &chunk[..count]),
            Err(err) => {
                logger::error(&format!("Calculating checksum failed: {}", err), &[]);
                return UNREADABLE.to_string();
            }
        }
    }
}

pub async fn verify_server_system_config(app: &AppState, ctx: &Ctx, endpoint_server_pools: &EndpointServerPools, gm: &grid::Manager) -> Result<()> {
    PeerVerification::new(app, ctx, endpoint_server_pools, gm).run().await
}

/// What the rounds of a verification have found out about the peers.
pub(crate) struct VerificationFindings {
    pub online_servers: usize,
    pub offline_endpoints: Vec<Error>,
    pub incorrect_configs: Vec<Error>,
}

/// What a node that waits for `required` peers says about the ones it has found so far.
pub(crate) fn waiting_messages(required: usize, findings: &VerificationFindings) -> Vec<String> {
    let mut messages = vec![format!("Waiting for at least {required} remote servers with valid configuration to be online")];
    if !findings.offline_endpoints.is_empty() {
        messages.push(format!("Following servers are currently offline or unreachable {}", fmt_err_slice(&findings.offline_endpoints)));
    }
    if !findings.incorrect_configs.is_empty() {
        messages.push(format!("Following servers have mismatching configuration {}", fmt_err_slice(&findings.incorrect_configs)));
    }
    messages
}

/// The check of the server configuration against the peers at start-up: it asks them in rounds until at least half of
/// them are online with a configuration that matches.
struct PeerVerification<'a> {
    app: &'a AppState,
    ctx: &'a Ctx,
    config: ServerSystemConfig,
    clients: Vec<BootstrapRESTClient>,
    // the findings are shared by the concurrent checks of a round
    findings: parking_lot::Mutex<VerificationFindings>,
}

impl<'a> PeerVerification<'a> {
    /// After this many rounds without success the waiting is logged.
    const ROUNDS_BEFORE_LOGGING: i32 = 20;

    fn new(app: &'a AppState, ctx: &'a Ctx, endpoint_server_pools: &EndpointServerPools, gm: &grid::Manager) -> Self {
        let host = app.host_ports();
        PeerVerification {
            app,
            ctx,
            config: get_server_system_cfg(endpoint_server_pools, &host.node.sys_dirs(), host.node.meta_prefix()),
            clients: new_bootstrap_rest_clients(endpoint_server_pools, gm),
            findings: parking_lot::Mutex::new(VerificationFindings { online_servers: 0, offline_endpoints: Vec::new(), incorrect_configs: Vec::new() }),
        }
    }

    async fn run(&self) -> Result<()> {
        let mut rounds: i32 = 0;
        while self.findings.lock().online_servers < self.clients.len() / 2 {
            self.findings.lock().online_servers = 0;
            futures::future::join_all(self.clients.iter().map(|client| self.check(client))).await;
            // select { case <-ctx.Done(): return ctx.Err() default: ... }
            if let Some(error) = self.ctx.err() {
                return Err(error.into());
            }
            // Sleep and stagger to avoid blocked CPU and thundering
            // herd upon start up sequence.
            let jitter = Duration::from_nanos(rand::rng().random_range(0..Duration::from_millis(100).as_nanos() as u64));
            tokio::time::sleep(Duration::from_millis(25) + jitter).await;
            rounds += 1;
            let mut findings = self.findings.lock();
            // after 20 rounds start logging that servers are not reachable yet
            if rounds >= Self::ROUNDS_BEFORE_LOGGING {
                self.log_waiting(&findings);
                rounds = 0; // reset to log again after 20 rounds.
            }
            findings.offline_endpoints = Vec::new();
            findings.incorrect_configs = Vec::new();
        }
        Ok(())
    }

    fn log_waiting(&self, findings: &VerificationFindings) {
        for message in waiting_messages(self.clients.len() / 2, findings) {
            logger::info(&message, &[]);
        }
    }

    /// Verifies the configuration of one peer and notes what came out.
    async fn check(&self, client: &BootstrapRESTClient) {
        let ctx = self.ctx.with_timeout(Duration::from_secs(2));
        let verified = client.verify(self.app, &ctx, &self.config).await;
        ctx.cancel();
        let mut findings = self.findings.lock();
        match verified {
            Err(error) => {
                bootstrap_trace_msg(self.app, &format!("bootstrapVerify: {}, endpoint: {}", error, client));
                if is_network_error(Some(&error)) {
                    findings.offline_endpoints.push(anyhow!("{} is unreachable: {}", client, error));
                } else {
                    boot_log_once_if(&Ctx::background(), &anyhow!("{} has incorrect configuration: {}", client, error), &format!("incorrect_{}", client.string()), &[]);
                    findings.incorrect_configs.push(anyhow!("{} has incorrect configuration: {}", client, error));
                }
            }
            Ok(()) => findings.online_servers += 1,
        }
    }
}

pub(crate) fn new_bootstrap_rest_clients(endpoint_server_pools: &EndpointServerPools, gm: &grid::Manager) -> Vec<BootstrapRESTClient> {
    let mut seen_client = set::new_string_set();
    let mut clnts: Vec<BootstrapRESTClient> = Vec::new();
    for ep in endpoint_server_pools.iter() {
        for endpoint in ep.endpoints.iter() {
            if endpoint.is_local {
                continue;
            }
            if seen_client.includes(&endpoint.host) {
                continue;
            }
            seen_client.add_entry(endpoint.host.clone());
            // A peer the grid manager has no connection for cannot be asked.
            if let Some(grid_conn) = gm.connection(&endpoint.grid_host()) {
                clnts.push(BootstrapRESTClient { grid_conn });
            }
        }
    }
    clnts
}
