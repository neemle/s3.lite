use s3lite_admin_types as admin_types;
use s3lite_s3client as s3client;
use crate::internal::http as xhttp;
use crate::cmd::{
    AuthCtx, COMMIT_ID, InfraState, LifeState, RELEASE_TAG, VERSION, host_stats,
};
use s3lite_types::cmd::{
    Endpoint, InsufficientReadQuorum, InsufficientWriteQuorum, StorageError,
    is_err_bucket_not_found, is_err_object_not_found,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_etcd::cmd::ConfigError;
use s3lite_types::domain::types::{ErasureError, PeerError};
use anyhow::{Error, Result};
use s3lite_ports::cmd::{LocalDrives, ObjectOptions};
use s3lite_erasure::cmd::count_errs;
use s3lite_kernel::domain::kernel::pathjoin::get_key_separator;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use crate::internal::logger;
use s3lite_hash::internal::hash;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use crate::cmd::lowered::cmd_shared_with_handlers::marker_present::container_marker_present;
use crate::cmd::lowered::cmd_shared_with_handlers::constants::{ETAG_REGEX, SERVER_DEBUG_LOG};
use crate::cmd::lowered::cmd_shared_with_handlers::boot_trace::BootTrace;
use crate::cmd::lowered::cmd_shared_with_handlers::user_agent::UserAgent;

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

fn print_bootstrap_debug(output: &mut dyn std::io::Write, debug: bool, msg: &str) {
    if debug {
        let time = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        writeln!(output, "{time}  bootstrap:  {msg}").expect("failed to print the bootstrap trace");
    }
}

pub fn bootstrap_trace_msg<'a>(bt: impl Into<BootTrace<'a>>, msg: &str) {
    let app = bt.into();
    let info = admin_types::TraceInfo {
        trace_type: admin_types::TRACE_BOOTSTRAP,
        time: utc_now(),
        node_name: app.rt.node.local_node_name(),
        func_name: "BOOTSTRAP".to_string(),
        message: format!("{} {}", logger::get_source(2), msg),
        ..Default::default()
    };
    app.tele.bootstrap_tracer.record(info.clone());

    print_bootstrap_debug(&mut std::io::stdout(), *SERVER_DEBUG_LOG, msg);

    let no_subs = app.tele.trace.num_subscribers(admin_types::TRACE_BOOTSTRAP) == 0;
    if no_subs {
        return;
    }

    app.tele.trace.publish(info);
}

pub async fn bootstrap_trace<'a, T>(bt: impl Into<BootTrace<'a>>, msg: &str, worker: impl std::future::Future<Output = T>) -> T {
    let app = bt.into();
    print_bootstrap_debug(&mut std::io::stdout(), *SERVER_DEBUG_LOG, msg);

    let now = std::time::Instant::now();
    let ret = worker.await;
    let dur = now.elapsed();

    let info = admin_types::TraceInfo {
        trace_type: admin_types::TRACE_BOOTSTRAP,
        time: utc_now(),
        node_name: app.rt.node.local_node_name(),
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

// getTokenSigningKey returns secret key used to sign JWT session tokens
pub fn get_token_signing_key(auth: &AuthCtx) -> Result<String> {
    let replication = auth.repl;
    let secret = auth.iam.active_cred.read().secret_key.clone();
    if replication.site_replication_sys.is_enabled() {
        // globalSiteReplicatorCred.Get is async while getTokenSigningKey has ~12 sync callers (IAM store, JWT
        // claim extraction, a batch_authz trait impl): bridged with the shared helper.
        let secret_key = s3lite_rt::block_on(replication.site_replicator_cred.get_value(auth.iam))?;
        return Ok(secret_key);
    }
    Ok(secret)
}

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

// getStorageViaEndpoint returns the drive UNGUARDED. It is for local callers
// only, whose arguments the server itself constructed. Anything serving a
// remote peer must go through storageRESTServer.getStorage(), which wraps this
// in guardedStorage to reject traversal in wire-supplied paths.
pub fn get_storage_via_endpoint(drives: &LocalDrives, endpoint: &Endpoint) -> Option<Arc<dyn StorageAPI>> {
    drives.via_endpoint(endpoint)
}

// canonicalizeETag returns ETag with leading and trailing double-quotes removed,
// if any present
pub fn canonicalize_e_tag(etag: &str) -> String {
    ETAG_REGEX.replace_all(etag, "$1").to_string()
}

// Keep the inherited user agent field order stable while identifying s3.lite as
// the maintained product. The style is:
//
//	s3.lite (<OS>; <ARCH>[; <MODE>][; dcos][; kubernetes][; docker][; source]) <VERSION> <RELEASE-TAG> <COMMIT-ID> [universe-<PACKAGE-NAME>] [helm-<HELM-VERSION>]
pub fn get_user_agent(mode: impl AsRef<str>) -> String {
    let mut user_agent = UserAgent::default();
    user_agent.push_platform(mode.as_ref());
    user_agent.push(" ", VERSION);
    user_agent.push(" ", RELEASE_TAG);
    user_agent.push(" ", COMMIT_ID);
    user_agent.push_orchestration_versions("/podinfo/labels");
    user_agent.push("; ", "");
    user_agent.push_cpu(host_stats::cpu_model());
    user_agent.push(")", "");
    user_agent.text
}

/// The HTTP server of `app` (the slot is guarded like the object layer slot).
pub fn new_http_server_of(infra: &InfraState, life: &LifeState) -> Option<Arc<xhttp::Server>> {
    let _g = infra.obj_layer_mutex.read();
    life.http_server.read().clone()
}

// multipartChecksumType returns the base checksum type recorded when a
// multipart upload was created. The boolean reports whether an algorithm was
// recorded at all.
pub fn multipart_checksum_type(metadata: &HashMap<String, String>) -> (hash::ChecksumType, bool) {
    let algorithm = metadata.get(hash::SRV_MULTIPART_CHECKSUM.get()).cloned().unwrap_or_default();
    if algorithm.is_empty() {
        return (hash::CHECKSUM_NONE, false);
    }
    let checksum_type = hash::new_checksum_type(&algorithm, &metadata.get(hash::SRV_MULTIPART_CHECKSUM_TYPE.get()).cloned().unwrap_or_default());
    if !checksum_type.is_set() {
        return (checksum_type, true);
    }
    (checksum_type.base(), true)
}

pub fn parse_request_token(token: &str) -> (String, i32) {
    if token.is_empty() {
        return (token.to_string(), -1);
    }
    let sep = get_key_separator();
    let Some(i) = token.find(&sep) else {
        return (token.to_string(), -1);
    };
    let Ok(node_index) = token[(i + sep.len())..].parse::<i32>() else { return (token.to_string(), -1) };
    let sub_token = token[..i].to_string();
    (sub_token, node_index)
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

#[cfg(test)]
#[path = "context_bootstrap_tests.rs"]
mod context_bootstrap_tests;
