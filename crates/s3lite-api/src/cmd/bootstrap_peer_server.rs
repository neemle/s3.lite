//! PORT OF go-src/cmd/bootstrap-peer-server.go (288 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
pub struct bootstrapRESTServer {
    pub rt: &'static RuntimeState,
}

//go:generate msgp -file=$GOFILE

// ServerSystemConfig - captures information about server configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerSystemConfig {
    pub NEndpoints: i64,
    pub CmdLines: Vec<String>,
    #[serde(rename = "MinioEnv")]
    pub SrvEnv: HashMap<String, String>,
    pub Checksum: String,
}

// helper for Go's %v formatting of a string slice
fn fmtSlice(v: &[String]) -> String {
    format!("[{}]", v.join(" "))
}

// helper for Go's %s formatting of an error slice
fn fmtErrSlice(v: &[Error]) -> String {
    format!("[{}]", v.iter().map(|e| e.to_string()).collect::<Vec<_>>().join(" "))
}

impl ServerSystemConfig {
    // Diff - returns error on first difference found in two configs.
    pub fn Diff(&self, s2: &ServerSystemConfig) -> Result<()> {
        let s1 = self;
        if s1.Checksum != s2.Checksum {
            return Err(anyhow!("Expected s3.lite binary checksum: {}, seen: {}", s1.Checksum, s2.Checksum));
        }

        let ns1 = s1.NEndpoints;
        let ns2 = s2.NEndpoints;
        if ns1 != ns2 {
            return Err(anyhow!("Expected number of endpoints {}, seen {}", ns1, ns2));
        }

        for (i, cmdLine) in s1.CmdLines.iter().enumerate() {
            if *cmdLine != s2.CmdLines[i] {
                return Err(anyhow!("Expected command line argument {}, seen {}", cmdLine, s2.CmdLines[i]));
            }
        }

        if s1.SrvEnv == s2.SrvEnv {
            return Ok(());
        }

        // Report differences in environment variables.
        let mut missing: Vec<String> = Vec::new();
        let mut mismatching: Vec<String> = Vec::new();
        for (k, v) in s1.SrvEnv.iter() {
            match s2.SrvEnv.get(k) {
                None => missing.push(k.clone()),
                Some(ev) => {
                    if v != ev {
                        mismatching.push(k.clone());
                    }
                }
            }
        }
        let mut extra: Vec<String> = Vec::new();
        for k in s2.SrvEnv.keys() {
            if !s1.SrvEnv.contains_key(k) {
                extra.push(k.clone());
            }
        }
        let mut msg = String::from("Expected environment names and values across all servers to be same: ");
        if missing.len() > 0 {
            msg += &format!("Missing environment values: {}. ", fmtSlice(&missing));
        }
        if mismatching.len() > 0 {
            msg += &format!("Mismatching environment values: {}. ", fmtSlice(&mismatching));
        }
        if extra.len() > 0 {
            msg += &format!("Extra environment values: {}. ", fmtSlice(&extra));
        }

        Err(anyhow!("{}", msg.trim()))
    }
}

// skipEnvs lists the variables (primary spelling) that are not compared between the nodes: credentials, per-node settings
// and the variables that only s3.lite knows (a Go peer never sends them, so comparing them would reject every Go peer).
pub static skipEnvs: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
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
    m.insert(bootstrapGoChecksumEnv);
    m.insert(s3lite_kernel::domain::kernel::sysdirs::ENV_SYS_DIR); // travels under its own name, see getServerSystemCfg
    m.insert(s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX); // likewise
    m.insert("S3LITE_CONSOLE_DIR");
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
fn addDeploymentSettings(envValues: &mut HashMap<String, String>, sys: &SysDirs, meta: MetaPrefix) {
    if sys.meta() != s3lite_kernel::domain::kernel::sysdirs::LEGACY_SYS_DIR {
        envValues.insert(s3lite_kernel::domain::kernel::sysdirs::ENV_SYS_DIR.to_string(), logger::HashString(sys.meta()));
    }
    if !meta.is_upstream() {
        let name = s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX;
        envValues.insert(name.to_string(), logger::HashString(meta.lower()));
    }
}

// The compared environment travels with the upstream spelling of the names (`envname::wire_name`): a Go peer
// compares by that name whichever spelling an operator used on a node.
pub fn getServerSystemCfg(endpoints: &EndpointServerPools, sys: &SysDirs, meta: MetaPrefix) -> ServerSystemConfig {
    let envs = env::List(envname::PRIMARY_PREFIX);
    let mut envValues: HashMap<String, String> = HashMap::with_capacity(envs.len());
    for envK in envs.iter() {
        // skip certain environment variables as part
        // of the whitelist and could be configured
        // differently on each nodes, update skipEnvs()
        // map if there are such environment values
        if skipEnvs.contains(envK.as_str()) {
            continue;
        }
        envValues.insert(envname::wire_name(envK), logger::HashString(&env::Get(envK, "")));
    }
    addDeploymentSettings(&mut envValues, sys, meta);
    let mut scfg = ServerSystemConfig { NEndpoints: endpoints.NEndpoints() as i64, SrvEnv: envValues, Checksum: binaryChecksum.clone(), ..Default::default() };
    let mut cmdLines: Vec<String> = Vec::new();
    for ep in endpoints.iter() {
        cmdLines.push(ep.CmdLine.clone());
    }
    scfg.CmdLines = cmdLines;
    scfg
}

impl bootstrapRESTServer {
    pub fn VerifyHandler(&self, params: &mut grid::MSS) -> (ServerSystemConfig, Option<grid::RemoteErr>) {
        (getServerSystemCfg(&self.rt.endpoints.read(), &self.rt.sys_dirs(), self.rt.meta_prefix()), None)
    }
}

pub static serverVerifyHandler: LazyLock<grid::SingleHandler<grid::MSS, ServerSystemConfig>> = LazyLock::new(|| {
    grid::NewSingleHandler::<grid::MSS, ServerSystemConfig>(
        grid::HandlerServerVerify,
        Arc::new(grid::NewMSS),
        Arc::new(|| ServerSystemConfig::default()),
    )
});

// registerBootstrapRESTHandlers - register bootstrap rest router.
pub fn registerBootstrapRESTHandlers(rt: &'static RuntimeState, gm: &grid::Manager) {
    let server = Arc::new(bootstrapRESTServer { rt });
    logger::FatalIf(
        serverVerifyHandler.Register(gm, Arc::new(move |params: &mut grid::MSS| server.VerifyHandler(params)), &[]),
        "unable to register handler", &[],
    );
}

// client to talk to bootstrap NEndpoints.
pub struct bootstrapRESTClient {
    pub gridConn: Option<Arc<grid::Connection>>,
}

impl bootstrapRESTClient {
    // Verify function verifies the server config.
    pub async fn Verify(&self, ctx: &Ctx, srcCfg: &ServerSystemConfig) -> Result<()> {
        if newObjectLayerFn().is_some() {
            return Ok(());
        }

        let recvCfg = serverVerifyHandler
            .Call(ctx.clone(), self.gridConn.as_ref().map(|c| &**c as &dyn grid::Requester), grid::NewMSS())
            .await?;
        // We do not need the response after returning.
        let res = srcCfg.Diff(&recvCfg);
        serverVerifyHandler.PutResponse(recvCfg);
        res
    }

    // Stringer provides a canonicalized representation of node.
    pub fn String(&self) -> String {
        self.gridConn.as_ref().unwrap().String()
    }
}

impl std::fmt::Display for bootstrapRESTClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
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
pub const bootstrapGoChecksumEnv: &str = "S3LITE_BOOTSTRAP_GO_CHECKSUM";

pub static binaryChecksum: LazyLock<String> = LazyLock::new(|| declaredBinaryChecksum().unwrap_or_else(getBinaryChecksum));

// declaredBinaryChecksum returns the MD5 declared by bootstrapGoChecksumEnv (32 hex digits, lower-cased) or None.
pub fn declaredBinaryChecksum() -> Option<String> {
    let v = std::env::var(bootstrapGoChecksumEnv).ok()?;
    let v = v.trim().to_ascii_lowercase();
    if v.is_empty() {
        return None;
    }
    if v.len() != 32 || !v.bytes().all(|c| c.is_ascii_hexdigit()) {
        logger::Error(&format!("{} must be the 32 hex digit MD5 of the Go binary, ignoring {:?}", bootstrapGoChecksumEnv, v), &[]);
        return None;
    }
    logger::Info(&format!("{} is set: reporting the declared binary checksum {} to peers (mixed Go/Rust deployment)", bootstrapGoChecksumEnv, v), &[]);
    Some(v)
}

pub fn getBinaryChecksum() -> String {
    let mut mw = md5::Md5::new();
    let binPath = match std::env::current_exe() {
        Ok(p) => p,
        Err(err) => {
            logger::Error(&format!("Calculating checksum failed: {}", err), &[]);
            return "00000000000000000000000000000000".to_string();
        }
    };
    let mut b = match std::fs::File::open(&binPath) {
        Ok(f) => f,
        Err(err) => {
            logger::Error(&format!("Calculating checksum failed: {}", err), &[]);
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

pub async fn verifyServerSystemConfig(app: &AppState, ctx: &Ctx, endpointServerPools: &EndpointServerPools, gm: &grid::Manager) -> Result<()> {
    let srcCfg = getServerSystemCfg(endpointServerPools, &app.rt.sys_dirs(), app.rt.meta_prefix());
    let clnts = newBootstrapRESTClients(endpointServerPools, gm);
    struct state {
        onlineServers: usize,
        offlineEndpoints: Vec<Error>,
        incorrectConfigs: Vec<Error>,
    }
    let mut retries: i32 = 0;
    // mu protects the shared state below
    let mu = parking_lot::Mutex::new(state { onlineServers: 0, offlineEndpoints: Vec::new(), incorrectConfigs: Vec::new() });
    while mu.lock().onlineServers < clnts.len() / 2 {
        mu.lock().onlineServers = 0;
        let mut futs = Vec::new();
        for clnt in clnts.iter() {
            let srcCfg = &srcCfg;
            let mu = &mu;
            futs.push(async move {
                // defer wg.Done()

                if clnt.gridConn.as_ref().unwrap().State() != grid::StateConnected {
                    mu.lock().offlineEndpoints.push(anyhow!("{} is unreachable: {}", clnt, *grid::ErrDisconnected));
                    return;
                }

                let ctx = ctx.with_timeout(Duration::from_secs(2));

                let err = clnt.Verify(&ctx, srcCfg).await;
                ctx.cancel();
                let mut st = mu.lock();
                match err {
                    Err(err) => {
                        bootstrapTraceMsg(app, &format!("bootstrapVerify: {}, endpoint: {}", err, clnt));
                        if !isNetworkError(Some(&err)) {
                            bootLogOnceIf(&Ctx::background(), &anyhow!("{} has incorrect configuration: {}", clnt, err), &format!("incorrect_{}", clnt.String()), &[]);
                            st.incorrectConfigs.push(anyhow!("{} has incorrect configuration: {}", clnt, err));
                        } else {
                            st.offlineEndpoints.push(anyhow!("{} is unreachable: {}", clnt, err));
                        }
                    }
                    Ok(()) => {
                        st.onlineServers += 1;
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
                logger::Info(&format!("Waiting for at least {} remote servers with valid configuration to be online", clnts.len() / 2), &[]);
                if st.offlineEndpoints.len() > 0 {
                    logger::Info(&format!("Following servers are currently offline or unreachable {}", fmtErrSlice(&st.offlineEndpoints)), &[]);
                }
                if st.incorrectConfigs.len() > 0 {
                    logger::Info(&format!("Following servers have mismatching configuration {}", fmtErrSlice(&st.incorrectConfigs)), &[]);
                }
                retries = 0; // reset to log again after 20 retries.
            }
            st.offlineEndpoints = Vec::new();
            st.incorrectConfigs = Vec::new();
        }
    }
    Ok(())
}

pub fn newBootstrapRESTClients(endpointServerPools: &EndpointServerPools, gm: &grid::Manager) -> Vec<bootstrapRESTClient> {
    let mut seenClient = set::NewStringSet();
    let mut clnts: Vec<bootstrapRESTClient> = Vec::new();
    for ep in endpointServerPools.iter() {
        for endpoint in ep.Endpoints.iter() {
            if endpoint.IsLocal {
                continue;
            }
            if seenClient.Contains(&endpoint.Host) {
                continue;
            }
            seenClient.Add(endpoint.Host.clone());
            clnts.push(bootstrapRESTClient { gridConn: gm.Connection(&endpoint.GridHost()) });
        }
    }
    clnts
}
