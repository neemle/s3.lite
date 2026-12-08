use crate::cmd::*;
use crate::prelude::*;
use md5::Digest;
use s3lite_ctx::Ctx;
use crate::pkg::{env, set};
use crate::internal::{grid, logger};
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use crate::cmd::bootstrap_peer_server::BootstrapRESTServer;
use crate::cmd::bootstrap_peer_server::ServerSystemConfig;
use crate::cmd::bootstrap_peer_server::constants::{BINARY_CHECKSUM, BOOTSTRAP_REFERENCE_CHECKSUM_ENV, SERVER_VERIFY_HANDLER, SKIP_ENVS};
use crate::cmd::bootstrap_peer_server::BootstrapRESTClient;
use crate::cmd::bootstrap_peer_server::VerificationFindings;
use crate::cmd::bootstrap_peer_server::peer_verification::PeerVerification;

/// The entry of the compared environment that carries the system directory.
const SYSTEM_VOLUME_ENTRY: &str = "S3LITE_SYSTEM_VOLUME";

// helper for the reference's %v formatting of a string slice
pub(super) fn fmt_slice(items: &[String]) -> String {
    format!("[{}]", items.join(" "))
}

// helper for the reference's %s formatting of an error slice
fn fmt_err_slice(items: &[Error]) -> String {
    format!("[{}]", items.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "))
}

/// Adds the settings that all nodes of a cluster must share to the compared environment map (the existing map: no wire
/// change). The system directory travels unless it is the one a non-default vendor profile derives, and the metadata prefix
/// travels only when it differs from the upstream value, so a node running the compatibility profile of an older server
/// stays indistinguishable from that server's nodes and any difference between two s3.lite nodes is reported as a mismatch
/// of the entry: `S3LITE_SYSTEM_VOLUME` (the system directory is the volume name of every inter-node storage call; no
/// variable sets it) and
/// `S3LITE_INTERNAL_META_PREFIX` (the prefix of internal metadata keys on disk and in storage calls).
fn add_deployment_settings(env_values: &mut HashMap<String, String>, sys_dirs: &SysDirs, metadata: MetaPrefix, vendor: &Vendor) {
    if vendor.is_default() || sys_dirs.meta() != vendor.sys_volume() {
        env_values.insert(SYSTEM_VOLUME_ENTRY.to_string(), logger::hash_string(sys_dirs.meta()));
    }
    if !metadata.is_upstream() {
        let name = s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX;
        env_values.insert(name.to_string(), logger::hash_string(metadata.lower()));
    }
}

// The compared environment travels with the upstream spelling of the names (`envname::wire_name`): a
// reference peer compares by that name whichever spelling an operator used on a node.
pub fn get_server_system_cfg(endpoints: &EndpointServerPools, sys_dirs: &SysDirs, metadata: MetaPrefix, vendor: &Vendor) -> ServerSystemConfig {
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
    add_deployment_settings(&mut env_values, sys_dirs, metadata, vendor);
    let mut scfg = ServerSystemConfig { n_endpoints: endpoints.n_endpoints() as i64, srv_env: env_values, checksum: BINARY_CHECKSUM.clone(), ..Default::default() };
    let mut cmd_lines: Vec<String> = Vec::new();
    for endpoint in endpoints.iter() {
        cmd_lines.push(endpoint.cmd_line.clone());
    }
    scfg.cmd_lines = cmd_lines;
    scfg
}

// registerBootstrapRESTHandlers - register bootstrap rest router.
pub(crate) fn register_bootstrap_rest_handlers(runtime: HostPorts<'static>, gm: &grid::Manager) {
    let server = Arc::new(BootstrapRESTServer { rt: runtime });
    logger::fatal_if(
        SERVER_VERIFY_HANDLER.register_handler(gm, Arc::new(move |parameters: &mut grid::MSS| server.verify_handler(parameters)), &[]),
        "unable to register handler", &[],
    );
}

// declaredBinaryChecksum returns the MD5 declared by bootstrapGoChecksumEnv (32 hex digits, lower-cased) or None.
pub fn declared_binary_checksum() -> Option<String> {
    declared_checksum_of(&s3lite_kernel::pkg::envname::var(BOOTSTRAP_REFERENCE_CHECKSUM_ENV)?)
}

// The checksum a declaration names: 32 hex digits, lower-cased; a declaration that is none of that is logged and ignored.
pub(crate) fn declared_checksum_of(raw: &str) -> Option<String> {
    let checksum = raw.trim().to_ascii_lowercase();
    if checksum.is_empty() {
        return None;
    }
    if checksum.len() != 32 || !checksum.bytes().all(|character| character.is_ascii_hexdigit()) {
        logger::error(&format!("{} must be the 32 hex digit MD5 of the Go binary, ignoring {:?}", BOOTSTRAP_REFERENCE_CHECKSUM_ENV, checksum), &[]);
        return None;
    }
    logger::info(&format!("{} is set: reporting the declared binary checksum {} to peers (mixed Go/Rust deployment)", BOOTSTRAP_REFERENCE_CHECKSUM_ENV, checksum), &[]);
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
