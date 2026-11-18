//! PORT OF go-src/cmd/bootstrap-peer-server.go (288 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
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
    pub rt: &'static RuntimeState,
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
fn fmt_slice(v: &[String]) -> String {
    format!("[{}]", v.join(" "))
}

// helper for Go's %s formatting of an error slice
fn fmt_err_slice(v: &[Error]) -> String {
    format!("[{}]", v.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "))
}

impl ServerSystemConfig {
    // Diff - returns error on first difference found in two configs.
    pub fn diff(&self, s2: &ServerSystemConfig) -> Result<()> {
        let s1 = self;
        if s1.checksum != s2.checksum {
            return Err(anyhow!("Expected s3.lite binary checksum: {}, seen: {}", s1.checksum, s2.checksum));
        }

        let ns1 = s1.n_endpoints;
        let ns2 = s2.n_endpoints;
        if ns1 != ns2 {
            return Err(anyhow!("Expected number of endpoints {}, seen {}", ns1, ns2));
        }

        for (i, cmd_line) in s1.cmd_lines.iter().enumerate() {
            if *cmd_line != s2.cmd_lines[i] {
                return Err(anyhow!("Expected command line argument {}, seen {}", cmd_line, s2.cmd_lines[i]));
            }
        }

        if s1.srv_env == s2.srv_env {
            return Ok(());
        }

        // Report differences in environment variables.
        let mut missing: Vec<String> = Vec::new();
        let mut mismatching: Vec<String> = Vec::new();
        for (k, v) in s1.srv_env.iter() {
            match s2.srv_env.get(k) {
                None => missing.push(k.clone()),
                Some(ev) => {
                    if v != ev {
                        mismatching.push(k.clone());
                    }
                }
            }
        }
        let mut extra: Vec<String> = Vec::new();
        for k in s2.srv_env.keys() {
            if !s1.srv_env.contains_key(k) {
                extra.push(k.clone());
            }
        }
        let mut message = String::from("Expected environment names and values across all servers to be same: ");
        if missing.len() > 0 {
            message += &format!("Missing environment values: {}. ", fmt_slice(&missing));
        }
        if mismatching.len() > 0 {
            message += &format!("Mismatching environment values: {}. ", fmt_slice(&mismatching));
        }
        if extra.len() > 0 {
            message += &format!("Extra environment values: {}. ", fmt_slice(&extra));
        }

        Err(anyhow!("{}", message.trim()))
    }
}

// skipEnvs lists the variables (primary spelling) that are not compared between the nodes: credentials, per-node settings
// and the variables that only s3.lite knows (a Go peer never sends them, so comparing them would reject every Go peer).
pub static SKIP_ENVS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    let mut m = HashSet::new();
    m.insert("S3LITE_OPTS");
    m.insert("S3LITE_CERT_PASSWD");
    m.insert("S3LITE_SERVER_DEBUG");
    m.insert("S3LITE_DSYNC_TRACE");
    m.insert("S3LITE_ROOT_USER");
    m.insert("S3LITE_ROOT_PASSWORD");
    m.insert("S3LITE_ACCESS_KEY");
    m.insert("S3LITE_SECRET_KEY");
    m.insert("S3LITE_OPERATOR_VERSION");
    m.insert("S3LITE_VSPHERE_PLUGIN_VERSION");
    m.insert("S3LITE_CI_CD");
    m.insert(BOOTSTRAP_GO_CHECKSUM_ENV);
    m.insert(s3lite_kernel::domain::kernel::sysdirs::ENV_SYS_DIR); // travels under its own name, see getServerSystemCfg
    m.insert(s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX); // likewise
    m.insert("S3LITE_S3CLIENT_TRACE");
    m.insert("S3LITE_DEFAULT_BUCKETS");
    m.insert("S3LITE_DEFAULT_ACCESS_KEY");
    m.insert("S3LITE_DEFAULT_SECRET_KEY");
    m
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
        (get_server_system_cfg(&self.rt.endpoints.read(), &self.rt.sys_dirs(), self.rt.meta_prefix()), None)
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
pub(crate) fn register_bootstrap_rest_handlers(runtime: &'static RuntimeState, gm: &grid::Manager) {
    let server = Arc::new(BootstrapRESTServer { rt: runtime });
    logger::fatal_if(
        SERVER_VERIFY_HANDLER.register_handler(gm, Arc::new(move |parameters: &mut grid::MSS| server.verify_handler(parameters)), &[]),
        "unable to register handler", &[],
    );
}

// client to talk to bootstrap NEndpoints.
pub(crate) struct BootstrapRESTClient {
    pub grid_conn: Option<Arc<grid::Connection>>,
}

impl BootstrapRESTClient {
    // Verify function verifies the server config.
    pub async fn verify(&self, app: &AppState, ctx: &Ctx, src_cfg: &ServerSystemConfig) -> Result<()> {
        if app.infra.object_layer().is_some() {
            return Ok(());
        }

        let recv_cfg = SERVER_VERIFY_HANDLER
            .call(ctx.clone(), self.grid_conn.as_ref().map(|c| &**c as &dyn grid::Requester), grid::new_mss())
            .await?;
        // We do not need the response after returning.
        let res = src_cfg.diff(&recv_cfg);
        SERVER_VERIFY_HANDLER.put_response(recv_cfg);
        res
    }

    // Stringer provides a canonicalized representation of node.
    pub fn string(&self) -> String {
        self.grid_conn.as_ref().unwrap().string()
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
    let v = std::env::var(BOOTSTRAP_GO_CHECKSUM_ENV).ok()?;
    let v = v.trim().to_ascii_lowercase();
    if v.is_empty() {
        return None;
    }
    if v.len() != 32 || !v.bytes().all(|c| c.is_ascii_hexdigit()) {
        logger::error(&format!("{} must be the 32 hex digit MD5 of the Go binary, ignoring {:?}", BOOTSTRAP_GO_CHECKSUM_ENV, v), &[]);
        return None;
    }
    logger::info(&format!("{} is set: reporting the declared binary checksum {} to peers (mixed Go/Rust deployment)", BOOTSTRAP_GO_CHECKSUM_ENV, v), &[]);
    Some(v)
}

pub(crate) fn get_binary_checksum() -> String {
    let mut mw = md5::Md5::new();
    let bin_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(err) => {
            logger::error(&format!("Calculating checksum failed: {}", err), &[]);
            return "00000000000000000000000000000000".to_string();
        }
    };
    let mut b = match std::fs::File::open(&bin_path) {
        Ok(f) => f,
        Err(err) => {
            logger::error(&format!("Calculating checksum failed: {}", err), &[]);
            return "00000000000000000000000000000000".to_string();
        }
    };

    // defer b.Close()
    let mut chunk = [0u8; 64 * 1024];
    while let Ok(n) = std::io::Read::read(&mut b, &mut chunk) {
        if n == 0 {
            break;
        }
        md5::Digest::update(&mut mw, &chunk[..n]);
    }
    hex::encode(mw.finalize())
}

pub async fn verify_server_system_config(app: &AppState, ctx: &Ctx, endpoint_server_pools: &EndpointServerPools, gm: &grid::Manager) -> Result<()> {
    let src_cfg = get_server_system_cfg(endpoint_server_pools, &app.rt.sys_dirs(), app.rt.meta_prefix());
    let clnts = new_bootstrap_rest_clients(endpoint_server_pools, gm);
    struct State {
        online_servers: usize,
        offline_endpoints: Vec<Error>,
        incorrect_configs: Vec<Error>,
    }
    let mut retries: i32 = 0;
    // mu protects the shared state below
    let mu = parking_lot::Mutex::new(State { online_servers: 0, offline_endpoints: Vec::new(), incorrect_configs: Vec::new() });
    while mu.lock().online_servers < clnts.len() / 2 {
        mu.lock().online_servers = 0;
        let mut futs = Vec::new();
        for clnt in clnts.iter() {
            let src_cfg = &src_cfg;
            let mu = &mu;
            futs.push(async move {
                // defer wg.Done()

                if clnt.grid_conn.as_ref().unwrap().state() != grid::STATE_CONNECTED {
                    mu.lock().offline_endpoints.push(anyhow!("{} is unreachable: {}", clnt, *grid::ERR_DISCONNECTED));
                    return;
                }

                let ctx = ctx.with_timeout(Duration::from_secs(2));

                let err = clnt.verify(app, &ctx, src_cfg).await;
                ctx.cancel();
                let mut st = mu.lock();
                match err {
                    Err(err) => {
                        bootstrap_trace_msg(app, &format!("bootstrapVerify: {}, endpoint: {}", err, clnt));
                        if !is_network_error(Some(&err)) {
                            boot_log_once_if(&Ctx::background(), &anyhow!("{} has incorrect configuration: {}", clnt, err), &format!("incorrect_{}", clnt.string()), &[]);
                            st.incorrect_configs.push(anyhow!("{} has incorrect configuration: {}", clnt, err));
                        } else {
                            st.offline_endpoints.push(anyhow!("{} is unreachable: {}", clnt, err));
                        }
                    }
                    Ok(()) => {
                        st.online_servers += 1;
                    }
                }
            });
        }
        futures::future::join_all(futs).await;

        // select { case <-ctx.Done(): return ctx.Err() default: ... }
        if let Some(err) = ctx.err() {
            return Err(err.into());
        } else {
            // Sleep and stagger to avoid blocked CPU and thundering
            // herd upon start up sequence.
            let jitter = Duration::from_nanos(rand::rng().random_range(0..Duration::from_millis(100).as_nanos() as u64));
            tokio::time::sleep(Duration::from_millis(25) + jitter).await;
            retries += 1;
            let mut st = mu.lock();
            // after 20 retries start logging that servers are not reachable yet
            if retries >= 20 {
                logger::info(&format!("Waiting for at least {} remote servers with valid configuration to be online", clnts.len() / 2), &[]);
                if st.offline_endpoints.len() > 0 {
                    logger::info(&format!("Following servers are currently offline or unreachable {}", fmt_err_slice(&st.offline_endpoints)), &[]);
                }
                if st.incorrect_configs.len() > 0 {
                    logger::info(&format!("Following servers have mismatching configuration {}", fmt_err_slice(&st.incorrect_configs)), &[]);
                }
                retries = 0; // reset to log again after 20 retries.
            }
            st.offline_endpoints = Vec::new();
            st.incorrect_configs = Vec::new();
        }
    }
    Ok(())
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
            clnts.push(BootstrapRESTClient { grid_conn: gm.connection(&endpoint.grid_host()) });
        }
    }
    clnts
}
