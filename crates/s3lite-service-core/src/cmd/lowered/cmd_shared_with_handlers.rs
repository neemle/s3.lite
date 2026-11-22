//! Items lowered out of `cmd/shared_with_handlers` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_types::cmd::os_is_not_exist;
use crate::cmd::RuntimeState;
use crate::cmd::TeleState;
use s3lite_types::reloc::usage::AdminError;
use crate::cmd::AppState;
use crate::cmd::AuthCtx;
use crate::cmd::BUCKET_OP_IGNORED_ERRS;
use s3lite_etcd::cmd::ConfigError;
use crate::cmd::PoolOpError::DecommissionAlreadyRunning;
use crate::cmd::PoolOpError::DecommissionComplete;
use crate::cmd::PoolOpError::DecommissionNotStarted;
use crate::cmd::PoolOpError::DecommissionRebalanceAlreadyRunning;
use s3lite_types::domain::types::ErasureError;
use anyhow::Error;
use s3lite_types::cmd::InsufficientReadQuorum;
use crate::cmd::ObjectLayerDeps;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::domain::types::PeerError;
use crate::cmd::PoolOpError::RebalanceDecommissionAlreadyRunning;
use crate::cmd::PoolOpError::RebalanceNotStarted;
use anyhow::Result;
use s3lite_types::cmd::StorageError;
use s3lite_erasure::cmd::count_errs;
use crate::cmd::get_key_separator;
use crate::cmd::internal_log_if;
use s3lite_types::cmd::is_err_bucket_not_found;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3client;
use crate::internal::config;
use crate::internal::event;
use crate::internal::logger;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_kernel::pkg::env;
use s3lite_kernel::pkg::sync::errgroup;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
use std::sync::Arc;

/// contextCanceled returns whether a context is canceled.
pub fn context_canceled(ctx: &Ctx) -> bool {
    ctx.is_cancelled()
}

/// bgContext returns a context that can be used for async operations.
/// Cancellation/timeouts are removed, so parent cancellations/timeout will
/// not propagate from parent.
/// Context values are preserved.
/// This can be used for goroutines that live beyond the parent context.
pub fn bg_context(parent: &Ctx) -> Ctx {
    parent.without_cancel()
}

// serverDebugLog will enable debug printing
pub static SERVER_DEBUG_LOG: LazyLock<bool> = LazyLock::new(|| env::get_value("_S3LITE_SERVER_DEBUG", config::ENABLE_OFF) == config::ENABLE_ON);

/// What a bootstrap trace event needs: the node name and the places the event goes to. Built from the process state
/// (`app`) or from the handles of an object layer (`&ObjectLayerDeps`).
#[derive(Clone, Copy)]
pub struct BootTrace<'a> {
    pub tele: &'a TeleState,
    pub rt: &'a RuntimeState,
}

impl<'a> From<&'a AppState> for BootTrace<'a> {
    fn from(app: &'a AppState) -> Self {
        Self { tele: &app.tele, rt: &app.rt }
    }
}

impl<'a> From<&'a ObjectLayerDeps> for BootTrace<'a> {
    fn from(deps: &'a ObjectLayerDeps) -> Self {
        Self { tele: deps.tele, rt: deps.rt }
    }
}

impl<'a> From<&AuthCtx<'a>> for BootTrace<'a> {
    fn from(auth: &AuthCtx<'a>) -> Self {
        Self { tele: auth.tele, rt: auth.rt }
    }
}

pub fn bootstrap_trace_msg<'a>(bt: impl Into<BootTrace<'a>>, msg: &str) {
    let app = bt.into();
    let info = admin_types::TraceInfo {
        trace_type: admin_types::TRACE_BOOTSTRAP,
        time: utc_now(),
        node_name: app.rt.local_node_name.read().clone(),
        func_name: "BOOTSTRAP".to_string(),
        message: format!("{} {}", logger::get_source(2), msg),
        ..Default::default()
    };
    app.tele.bootstrap_tracer.record(info.clone());

    if *SERVER_DEBUG_LOG {
        println!("{}  bootstrap:  {}", chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false), msg);
    }

    let no_subs = app.tele.trace.num_subscribers(admin_types::TRACE_BOOTSTRAP) == 0;
    if no_subs {
        return;
    }

    app.tele.trace.publish(info);
}

pub async fn bootstrap_trace<'a, T>(bt: impl Into<BootTrace<'a>>, msg: &str, worker: impl std::future::Future<Output = T>) -> T {
    let app = bt.into();
    if *SERVER_DEBUG_LOG {
        println!("{}  bootstrap:  {}", chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false), msg);
    }

    let now = std::time::Instant::now();
    let ret = worker.await;
    let dur = now.elapsed();

    let info = admin_types::TraceInfo {
        trace_type: admin_types::TRACE_BOOTSTRAP,
        time: utc_now(),
        node_name: app.rt.local_node_name.read().clone(),
        func_name: "BOOTSTRAP".to_string(),
        message: format!("{} {} (duration: {:?})", logger::get_source(2), msg, dur),
        ..Default::default()
    };
    app.tele.bootstrap_tracer.record(info.clone());

    if app.tele.trace.num_subscribers(admin_types::TRACE_BOOTSTRAP) == 0 {
        return ret;
    }

    app.tele.trace.publish(info);
    ret
}

pub fn config_retriable_errors(err: Option<&Error>) -> bool {
    let Some(err) = err else { return false };

    let not_initialized = err.to_string().contains("Server not initialized, please try again") ||
        s3lite_errkit::has(err, &PeerError::ServerNotInitialized);

    // Initializing sub-systems needs a retry mechanism for
    // the following reasons:
    //  - Read quorum is lost just after the initialization
    //    of the object layer.
    //  - Write quorum not met when upgrading configuration
    //    version is needed, migration is needed etc.

    // One of these retriable errors shall be retried.
    logger::errors_is_msg(err, &StorageError::DiskNotFound.to_string()) ||
        logger::errors_is_msg(err, &ConfigError::NotFound.to_string()) ||
        logger::errors_is_msg(err, "context deadline exceeded") ||
        logger::errors_is_msg(err, &ErasureError::WriteQuorum.to_string()) ||
        logger::errors_is_msg(err, &ErasureError::ReadQuorum.to_string()) ||
        logger::errors_is_msg(err, "unexpected EOF") ||
        s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some() ||
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some() ||
        is_err_object_not_found(err) ||
        is_err_bucket_not_found(err) ||
        logger::errors_is_msg(err, "i/o timeout") || // os.ErrDeadlineExceeded
        not_initialized
}

pub const BUCKET_TARGETS_FILE: &str = "bucket-targets.json";

pub const BUCKET_QUOTA_CONFIG_FILE: &str = "quota.json";

pub const OBJECT_LOCK_CONFIG: &str = "object-lock.xml";

pub const BUCKET_TAGGING_CONFIG: &str = "tagging.xml";

pub const BUCKET_REPLICATION_CONFIG: &str = "replication.xml";

pub const BUCKET_VERSIONING_CONFIG: &str = "versioning.xml";

// Policy configuration file.
pub const BUCKET_POLICY_CONFIG: &str = "policy.json";

// Bucket Encryption configuration file name.
pub const BUCKET_SSE_CONFIG: &str = "bucket-encryption.xml";

// Lifecycle configuration file.
pub const BUCKET_LIFECYCLE_CONFIG: &str = "lifecycle.xml";

pub const BUCKET_NOTIFICATION_CONFIG: &str = "notification.xml";

// PoolOpError - why a decommission or rebalance request is refused or stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PoolOpError {
    #[error("Decommission cannot be started, rebalance is already in progress")]
    DecommissionRebalanceAlreadyRunning,
    #[error("Rebalance cannot be started, decommission is already in progress")]
    RebalanceDecommissionAlreadyRunning,
    #[error("decommission is already in progress")]
    DecommissionAlreadyRunning,
    #[error("decommission is complete, please remove the servers from command-line")]
    DecommissionComplete,
    #[error("decommission is not in progress")]
    DecommissionNotStarted,
    #[error("rebalance not started")]
    RebalanceNotStarted,
}

pub const SUB_CLAIM: &str = "sub";

// JWT claim to check the parent user
pub const PARENT_CLAIM: &str = "parent";

// Role Claim key
pub const ROLE_ARN_CLAIM: &str = "roleArn";

// STS revoke type claim key
pub const TOKEN_REVOKE_TYPE_CLAIM: &str = "tokenRevokeType";

// copyRewritesObjectData reports whether the object layer stores new object data
// for this copy instead of updating metadata in place or adding a
// self-referential version. The selected pool must contain the source data to
// add a reference. metadataOnly already excludes legacy sources, which the
// object layer always rewrites.
pub fn copy_rewrites_object_data(metadata_only: bool, src_opts: &ObjectOptions, dst_opts: &ObjectOptions) -> bool {
    if !metadata_only || dst_opts.copy_plan.as_ref().is_some_and(|plan| plan.rewrite) {
        return true;
    }
    if !dst_opts.version_id.is_empty() && src_opts.version_id == dst_opts.version_id {
        // In-place update of the addressed version.
        return false;
    } else if !dst_opts.versioned && src_opts.version_id.is_empty() {
        // In-place update of an unversioned object.
        return false;
    } else if dst_opts.versioned && src_opts.version_id != dst_opts.version_id {
        // A new version referencing the existing data.
        return false;
    }
    true
}

pub fn is_remote_tagging_not_found(err: Option<&Error>) -> bool {
    if err.is_none() {
        return false;
    }
    let code = s3client::to_error_response(err.unwrap()).code;
    code == "NoSuchKey" || code == "NoSuchVersion"
}

// error returned when remote tier is not found
pub static ERR_TIER_NOT_FOUND: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierNotFound".to_string(),
    message: "Specified remote tier was not found".to_string(),
    status_code: 404, // http.StatusNotFound
});

// error returned when remote tier name is not in uppercase
pub static ERR_TIER_NAME_NOT_UPPERCASE: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierNameNotUpperCase".to_string(),
    message: "Tier name must be in uppercase".to_string(),
    status_code: 400, // http.StatusBadRequest
});

// error returned when remote tier already exists
pub static ERR_TIER_ALREADY_EXISTS: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierAlreadyExists".to_string(),
    message: "Specified remote tier already exists".to_string(),
    status_code: 409, // http.StatusConflict
});

pub fn check_disk_fatal_errs(errs: &[Option<anyhow::Error>]) -> Option<anyhow::Error> {
    // This returns a common error if all errors are
    // same errors, then there is no point starting
    // the server.
    macro_rules! chk {
        ($e:expr_2021) => {
            if count_errs(errs, Some(&$e as &dyn s3lite_errkit::ErrMatch)) == errs.len() {
                return Some($e.into());
            }
        };
    }
    chk!(StorageError::UnsupportedDisk);
    chk!(StorageError::DiskAccessDenied);
    chk!(StorageError::FileAccessDenied);
    chk!(StorageError::DiskNotDir);
    chk!(StorageError::FaultyDisk);
    chk!(StorageError::XLBackend);

    None
}

pub const HEALTH_CHECK_PATH_PREFIX: &str = "/minio/health"; // sysReservedBucketPath + healthCheckPath

pub const HEALTH_CHECK_LIVENESS_PATH: &str = "/live";

// serverConnStats holds transferred bytes from/to the server
#[derive(Debug, Clone, Default)]
pub struct ServerConnStats {
    pub internode_input_bytes: u64,
    pub internode_output_bytes: u64,
    pub s3_input_bytes: u64,
    pub s3_output_bytes: u64,
}

/// Runs `call` on every target, each on its own task (`concurrency` caps how many run at once, 0 means no cap), and returns what
/// the calls produced next to their errors.
pub async fn fan_out_all<Target, Output, Call, Pending>(targets: &[Target], concurrency: usize, call: Call) -> (Vec<Output>, Vec<Option<Error>>)
where
    Output: Default + Send + 'static,
    Call: Fn(&Target) -> Pending,
    Pending: std::future::Future<Output = Result<Output>> + Send + 'static,
{
    let group = errgroup::with_n_errs(targets.len()).with_concurrency(concurrency);
    let outputs: Arc<parking_lot::Mutex<Vec<Output>>> = Arc::new(parking_lot::Mutex::new((0..targets.len()).map(|_| Output::default()).collect()));
    for (index, target) in targets.iter().enumerate() {
        let pending = call(target);
        let outputs = outputs.clone();
        group.go(async move {
            let output = pending.await?;
            outputs.lock()[index] = output;
            Ok(())
        }, index);
    }
    let errs = group.wait().await;
    let outputs = std::mem::take(&mut *outputs.lock());
    (outputs, errs)
}

/// The errors a bucket operation tolerates when it reduces the errors of its drives or peers.
pub fn bucket_op_ignored_errs() -> Vec<&'static dyn s3lite_errkit::ErrMatch> {
    BUCKET_OP_IGNORED_ERRS.iter().map(|error| error as &dyn s3lite_errkit::ErrMatch).collect()
}

pub fn parse_request_token(token: &str) -> (String, i32) {
    if token.is_empty() {
        return (token.to_string(), -1);
    }
    let sep = get_key_separator();
    let Some(i) = token.find(&sep) else {
        return (token.to_string(), -1);
    };
    let Ok(node_index) = token[(i + sep.len())..].parse::<isize>() else { return (token.to_string(), -1) };
    let sub_token = token[..i].to_string();
    (sub_token, node_index as i32)
}

// IsDocker - returns if the environment s3.lite is running in docker or
// not. The check is a simple file existence check.
//
// https://github.com/moby/moby/blob/master/daemon/initlayer/setup_unix.go
// https://github.com/containers/podman/blob/master/libpod/runtime.go
//
//	"/.dockerenv":        "file",
//	"/run/.containerenv": "file",
pub fn is_docker() -> bool {
    container_marker_present(&["/.dockerenv", "/run/.containerenv"])
}

// Whether one of the files that a container runtime creates exists; with none of them the container specific environment
// decides. An error other than a missing file is logged and counts as no container.
pub fn container_marker_present(env_files: &[&str]) -> bool {
    let mut err: Option<Error> = None;
    for envfile in env_files {
        match std::fs::metadata(envfile) {
            Ok(_) => {
                return true;
            }
            Err(error) => {
                err = Some(error.into());
            }
        }
    }
    if err.as_ref().is_some_and(os_is_not_exist) {
        // if none of the files are present we may be running inside
        // CRI-O, Containerd etc..
        // Fallback to our container specific ENVs if they are set.
        return env::is_set("S3LITE_ACCESS_KEY_FILE");
    }

    // Log error, as we will not propagate it to caller
    internal_log_if(&GLOBAL_CONTEXT, err.as_ref(), &[]);

    err.is_none()
}

// IsKubernetes returns true if s3.lite is running in kubernetes.
pub fn is_kubernetes() -> bool {
    // Kubernetes env used to validate if we are
    // indeed running inside a kubernetes pod
    // is KUBERNETES_SERVICE_HOST
    // https://github.com/kubernetes/kubernetes/blob/master/pkg/kubelet/kubelet_pods.go#L541
    !env::get_value("KUBERNETES_SERVICE_HOST", "").is_empty()
}

pub static ORCHESTRATED: LazyLock<bool> = LazyLock::new(|| is_kubernetes() || is_docker());
