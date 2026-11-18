//! Items that the Go package keeps in handler files (`api_router`, `common_main`, `server_main`, the per-bucket-config
//! handlers, ...) but that the services need: relocated here so the services never depend on the inbound crate.
#![warn(unused_must_use)]
use super::*;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_time::Timestamp;
use crate::prelude::*;
use chrono::DateTime;
use chrono::Utc;
use crate::admin_types;
use crate::s3_client as s3client;
use crate::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use crate::internal::config;
use crate::internal::event;
use crate::internal::grid;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::internal::bucket::lifecycle;
use crate::pkg::env;
use crate::pkg::sync::errgroup;
use std::sync::LazyLock;
use regex::Regex;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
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

pub const SUB_CLAIM: &str = "sub";

// JWT claim to check the parent user
pub const PARENT_CLAIM: &str = "parent";

// Role Claim key
pub const ROLE_ARN_CLAIM: &str = "roleArn";

// STS revoke type claim key
pub const TOKEN_REVOKE_TYPE_CLAIM: &str = "tokenRevokeType";

pub const STS_REQUEST_BODY_LIMIT: i64 = 10 * (1 << 20); // 10 MiB


// copyRewritesObjectData reports whether the object layer stores new object data
// for this copy instead of updating metadata in place or adding a
// self-referential version. The selected pool must contain the source data to
// add a reference. metadataOnly already excludes legacy sources, which the
// object layer always rewrites.
pub fn copy_rewrites_object_data(metadata_only: bool, src_opts: &ObjectOptions, dst_opts: &ObjectOptions) -> bool {
    if !metadata_only || dst_opts.copy_plan.as_ref().is_some_and(|v| v.rewrite) {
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

pub(crate) fn is_remote_tagging_not_found(err: Option<&Error>) -> bool {
    if err.is_none() {
        return false;
    }
    let code = s3client::to_error_response(err.unwrap()).code;
    code == "NoSuchKey" || code == "NoSuchVersion"
}


// When an upload exceeds encryptBufferThreshold ...
pub const ENCRYPT_BUFFER_THRESHOLD: i64 = 1 << 20;

// add an input buffer of this size.
pub const ENCRYPT_BUFFER_SIZE: i64 = 1 << 20;




// error returned when remote tier is not found
pub(crate) static ERR_TIER_NOT_FOUND: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierNotFound".to_string(),
    message: "Specified remote tier was not found".to_string(),
    status_code: 404, // http.StatusNotFound
});

// error returned when remote tier name is not in uppercase
pub(crate) static ERR_TIER_NAME_NOT_UPPERCASE: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierNameNotUpperCase".to_string(),
    message: "Tier name must be in uppercase".to_string(),
    status_code: 400, // http.StatusBadRequest
});

// error returned when remote tier already exists
pub(crate) static ERR_TIER_ALREADY_EXISTS: LazyLock<AdminError> = LazyLock::new(|| AdminError {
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

pub(crate) async fn delete_object_versions(
    app: &AppState,
    o: &dyn ObjectLayer,
    bucket: &str,
    to_del: Vec<ObjectToDelete>,
    lc_event: &[lifecycle::Event],
) {
    let mut to_del = to_del;
    let mut remaining = to_del.clone();
    while !remaining.is_empty() {
        if to_del.len() > MAX_DELETE_LIST as usize {
            remaining = to_del[MAX_DELETE_LIST as usize..].to_vec();
            to_del.truncate(MAX_DELETE_LIST as usize);
        } else {
            remaining = Vec::new();
        }
        let vc = app.buckets.bucket_versioning_sys.get_value(bucket).await.unwrap_or_default();
        let (deleted_objs, errs) = o
            .delete_objects(
                &GLOBAL_CONTEXT, bucket,
                to_del.clone(),
                ObjectOptions {
                    prefix_enabled_fn: Some({
                        let vc = vc.clone();
                        Arc::new(move |prefix: &str| vc.prefix_enabled(prefix))
                    }),
                    version_suspended: vc.suspended(),
                    expiration: ExpirationOptions { expire: true, ..Default::default() },
                    ..Default::default()
                },
            )
            .await;

        for (i, dobj) in deleted_objs.iter().enumerate() {
            if let Some(err) = errs[i].as_ref()
                && !is_err_object_not_found(err) && !is_err_version_not_found(err) {
                    // Only a completed delete, or one confirmed already absent, is
                    // a removal. After a refusal, a quorum, configuration or any
                    // other error the version may remain; never announce it as
                    // removed. Report it as not done; the next scan re-evaluates
                    // it.
                    let oi = ObjectInfo {
                        bucket: bucket.to_string(),
                        name: to_del[i].object_name.clone(),
                        version_id: to_del[i].version_id.clone(),
                        ..Default::default()
                    };
                    let trace_fn = app.ilm.lifecycle_sys.trace(oi.clone());
                    report_ilm_expiry_not_done(
                        app, &GLOBAL_CONTEXT, &oi,
                        lc_event[i].clone(),
                        LC_EVENT_SRC_SCANNER,
                        Some(err),
                        &format!("noncurrent-expiry{}", oi.name),
                        &|event: &str, metadata: HashMap<String, String>, e: Option<&Error>| trace_fn(event, Some(metadata), e),
                    );
                    continue;
                }
            let oi = ObjectInfo {
                bucket: bucket.to_string(),
                name: dobj.object_name.clone(),
                version_id: dobj.version_id.clone(),
                ..Default::default()
            };
            let trace_fn: Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync> = Arc::from(app.ilm.lifecycle_sys.trace(oi.clone()));
            let tags = new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, lc_event[i].clone()).tags();

            // Send audit for the lifecycle delete operation
            audit_log_lifecycle(&app.rt, &GLOBAL_CONTEXT, oi, (ILM_EXPIRY, tags), trace_fn);

            let mut ev_args = EventArgs {
                event_name: event::OBJECT_REMOVED_DELETE,
                bucket_name: bucket.to_string(),
                object: ObjectInfo {
                    name: dobj.object_name.clone(),
                    version_id: dobj.version_id.clone(),
                    ..Default::default()
                },
                user_agent: "Internal: [ILM-Expiry]".to_string(),
                host: app.rt.local_node_name.read().clone(),
                ..Default::default()
            };
            if let Some(err) = errs[i].as_ref() {
                ev_args.resp_elements = HashMap::from([(
                    "error".to_string(),
                    format!("failed to delete {}({}), with error {}", dobj.object_name, dobj.version_id, err),
                )]);
            }
            send_event_to(app, ev_args);
        }
        to_del = remaining.clone();
    }
}
pub const HEALTH_CHECK_PATH_PREFIX: &str = "/minio/health"; // sysReservedBucketPath + healthCheckPath

pub const HEALTH_CHECK_READINESS_PATH: &str = "/ready";

pub const HEALTH_CHECK_LIVENESS_PATH: &str = "/live";







// Keep the inherited user agent field order stable while identifying s3.lite as
// the maintained product. The style is:
//
//	s3.lite (<OS>; <ARCH>[; <MODE>][; dcos][; kubernetes][; docker][; source]) <VERSION> <RELEASE-TAG> <COMMIT-ID> [universe-<PACKAGE-NAME>] [helm-<HELM-VERSION>]
pub fn get_user_agent(mode: impl AsRef<str>) -> String {
    let mode: &str = mode.as_ref();
    let mut user_agent_parts: Vec<String> = vec![];
    // Helper function to concisely append a pair of strings to a
    // the user-agent slice.
    let mut ua_append = |p: &str, q: &str| {
        user_agent_parts.push(p.to_string());
        user_agent_parts.push(q.to_string());
    };
    ua_append(SRV_UA_NAME, " (");
    ua_append("", std::env::consts::OS);
    ua_append("; ", std::env::consts::ARCH);
    if !mode.is_empty() {
        ua_append("; ", mode);
    }
    if is_dcos() {
        ua_append("; ", "dcos");
    }
    if is_kubernetes() {
        ua_append("; ", "kubernetes");
    }
    if is_docker() {
        ua_append("; ", "docker");
    }
    if is_bosh() {
        ua_append("; ", "bosh");
    }
    if is_source_build() {
        ua_append("; ", "source");
    }

    ua_append(" ", VERSION);
    ua_append(" ", RELEASE_TAG);
    ua_append(" ", COMMIT_ID);
    if is_dcos() {
        let universe_pkg_version = env::get_value("MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION", "");
        // On DC/OS environment try to the get universe package version.
        if !universe_pkg_version.is_empty() {
            ua_append(" universe-", &universe_pkg_version);
        }
    }

    if is_kubernetes() {
        // In Kubernetes environment, try to fetch the helm package version
        let helm_chart_version = get_helm_version("/podinfo/labels");
        if !helm_chart_version.is_empty() {
            ua_append(" helm-", &helm_chart_version);
        }
        // In Kubernetes environment, try to fetch the Operator, VSPHERE plugin version
        let op_version = env::get_value("S3LITE_OPERATOR_VERSION", "");
        if !op_version.is_empty() {
            ua_append(" operator-", &op_version);
        }
        let vsphere_version = env::get_value("S3LITE_VSPHERE_PLUGIN_VERSION", "");
        if !vsphere_version.is_empty() {
            ua_append(" vsphere-plugin-", &vsphere_version);
        }
    }

    if is_pcf_tile() {
        let pcf_tile_version = env::get_value("S3LITE_PCF_TILE_VERSION", "");
        if !pcf_tile_version.is_empty() {
            ua_append(" pcf-tile-", &pcf_tile_version);
        }
    }
    ua_append("; ", "");

    if let Some(cpu) = host_stats::cpu_model() {
        ua_append(
            " CPU ",
            &format!(
                "(total_cpus:{}, total_cores:{}; vendor:{}; family:{}; model:{}; stepping:{}; model_name:{})",
                cpu.total_cpus, cpu.total_cores, cpu.vendor, cpu.family, cpu.model, cpu.stepping, cpu.model_name
            ),
        );
    }
    ua_append(")", "");

    user_agent_parts.join("")
}

// serverConnStats holds transferred bytes from/to the server
#[derive(Debug, Clone, Default)]
pub(crate) struct ServerConnStats {
    pub internode_input_bytes: u64,
    pub internode_output_bytes: u64,
    pub s3_input_bytes: u64,
    pub s3_output_bytes: u64,
}

// ServerHTTPAPIStats holds total number of HTTP operations from/to the server,
// including the average duration the call was spent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerHTTPAPIStats {
    #[serde(rename = "apiStats")]
    pub api_stats: HashMap<String, i64>,
}

// ServerHTTPStats holds all type of http operations performed to/from the server
// including their average execution time.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerHTTPStats {
    #[serde(rename = "s3RequestsInQueue")]
    pub s3_requests_in_queue: i32,
    #[serde(rename = "s3RequestsIncoming")]
    pub s3_requests_incoming: u64,
    #[serde(rename = "currentS3Requests")]
    pub current_s3_requests: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Requests")]
    pub total_s3_requests: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Errors")]
    pub total_s3_errors: ServerHTTPAPIStats,
    #[serde(rename = "totalS35xxErrors")]
    pub total_s35xx_errors: ServerHTTPAPIStats,
    #[serde(rename = "totalS34xxErrors")]
    pub total_s34xx_errors: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Canceled")]
    pub total_s3_canceled: ServerHTTPAPIStats,
    #[serde(rename = "totalS3RejectedAuth")]
    pub total_s3_rejected_auth: u64,
    #[serde(rename = "totalS3RejectedTime")]
    pub total_s3_rejected_time: u64,
    #[serde(rename = "totalS3RejectedHeader")]
    pub total_s3_rejected_header: u64,
    #[serde(rename = "totalS3RejectedInvalid")]
    pub total_s3_rejected_invalid: u64,
}

// PeerLocks holds server information result of one node
#[derive(Debug, Clone, Default)]
pub struct PeerLocks {
    pub addr: String,
    pub locks: HashMap<String, Vec<LockRequesterInfo>>,
}

// ServerProperties holds some server information such as, version, region
// uptime, etc..
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerProperties {
    #[serde(rename = "uptime")]
    pub uptime: i64,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "commitID")]
    pub commit_id: String,
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "region")]
    pub region: String,
    #[serde(rename = "sqsARN")]
    pub sqsarn: Vec<String>,
}

pub fn embed_file_in_zip(zip_writer: &mut ZipOut, name: &str, data: &[u8], file_mode: FileMode) -> Result<()> {
    // Send profiling data to zip as file
    zip_writer.add(name, file_mode.0, utc_now(), &mut std::io::Cursor::new(data))
}

/// ZipOut streams the admin exports (inspect, bucket and IAM metadata, profiles) as a zip. Entries carry data
/// descriptors, so the sink never has to seek; `close` writes the central directory and may be called twice.
pub struct ZipOut {
    zw: Option<zip::ZipWriter<zip::write::StreamWriter<Box<dyn std::io::Write + Send>>>>,
}

fn zip_entry_options(mode: u32, mtime: Timestamp) -> zip::write::SimpleFileOptions {
    let part = |v: u32| u8::try_from(v).unwrap_or(0);
    let year = u16::try_from(chrono::Datelike::year(&*mtime)).unwrap_or(1980);
    let stamp = zip::DateTime::from_date_and_time(
        year,
        part(chrono::Datelike::month(&*mtime)),
        part(chrono::Datelike::day(&*mtime)),
        part(chrono::Timelike::hour(&*mtime)),
        part(chrono::Timelike::minute(&*mtime)),
        part(chrono::Timelike::second(&*mtime)),
    );
    zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(mode & 0o777)
        .last_modified_time(stamp.unwrap_or(zip::DateTime::DEFAULT))
        .large_file(true)
}

impl ZipOut {
    pub fn new(w: Box<dyn std::io::Write + Send>) -> ZipOut {
        ZipOut { zw: Some(zip::ZipWriter::new_stream(w)) }
    }

    /// add writes one entry (a name that ends in a slash is a directory).
    pub fn add(&mut self, name: &str, mode: u32, mtime: Timestamp, r: &mut dyn std::io::Read) -> Result<()> {
        let options = zip_entry_options(mode, mtime);
        let zw = self.zw.as_mut().ok_or_else(|| anyhow!("zip: writer closed"))?;
        if name.ends_with('/') {
            zw.add_directory(name, options)?;
            return Ok(());
        }
        zw.start_file(name, options)?;
        std::io::copy(r, zw)?;
        Ok(())
    }

    pub fn close(&mut self) -> Result<()> {
        if let Some(zw) = self.zw.take() {
            zw.finish()?;
        }
        Ok(())
    }
}

/// ZipIn is an uploaded zip held in memory (bucket metadata and IAM imports).
pub struct ZipIn {
    zr: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
}

impl ZipIn {
    pub fn new(data: Vec<u8>) -> Result<ZipIn> {
        Ok(ZipIn { zr: zip::ZipArchive::new(std::io::Cursor::new(data))? })
    }

    pub fn names(&self) -> Vec<String> {
        self.zr.file_names().flatten().map(std::borrow::Cow::into_owned).collect()
    }

    /// open returns the named entry; a missing one is an `io::ErrorKind::NotFound` error.
    pub fn open(&mut self, name: &str) -> Result<zip::read::ZipFile<'_, std::io::Cursor<Vec<u8>>>> {
        self.zr.by_name(name).map_err(|e| match e {
            zip::result::ZipError::FileNotFound => std::io::Error::new(std::io::ErrorKind::NotFound, format!("open {name}: file does not exist")).into(),
            e => anyhow::Error::from(e),
        })
    }

    pub fn size(&mut self, name: &str) -> i64 {
        self.open(name).map_or(0, |f| f.size() as i64)
    }
}



pub async fn list_buckets_local(drives: &LocalDrives, ctx: &Ctx, options: BucketOptions, sys_dirs: &SysDirs) -> Result<Vec<BucketInfo>> {
    let local_drives = drives.snapshot();

    let quorum = local_drives.len() / 2;

    let mut buckets: Vec<BucketInfo> = Vec::with_capacity(32);
    let heal_buckets = dashmap::DashMap::<String, VolInfo>::new();

    // lists all unique buckets across drives.
    list_all_buckets(ctx, &local_drives, &heal_buckets, quorum as i64, sys_dirs).await?;

    // include deleted buckets in listBuckets output
    let deleted_buckets = dashmap::DashMap::<String, VolInfo>::new();

    if options.deleted {
        // lists all deleted buckets across drives.
        list_deleted_buckets(ctx, &local_drives, &deleted_buckets, quorum, sys_dirs).await?;
    }

    for entry in heal_buckets.iter() {
        let vol_info = entry.value();
        let mut bi = BucketInfo { name: vol_info.name.clone(), created: vol_info.created, ..Default::default() };
        if let Some(vi) = deleted_buckets.get(&vol_info.name) {
            bi.deleted = vi.created;
        }
        buckets.push(bi);
    }

    for entry in deleted_buckets.iter() {
        let v = entry.value();
        if !heal_buckets.contains_key(&v.name) {
            buckets.push(BucketInfo { name: v.name.clone(), deleted: v.created, ..Default::default() });
        }
    }

    Ok(buckets)
}

pub async fn heal_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts, sys_dirs: &SysDirs) -> Result<admin_types::HealResultItem> {
    let local_drives = drives.snapshot();

    // Initialize sync waitgroup.
    let g = errgroup::with_n_errs(local_drives.len());

    // Disk states slices
    let before_state: Arc<parking_lot::Mutex<Vec<String>>> = Arc::new(parking_lot::Mutex::new(vec![String::new(); local_drives.len()]));
    let after_state: Arc<parking_lot::Mutex<Vec<String>>> = Arc::new(parking_lot::Mutex::new(vec![String::new(); local_drives.len()]));

    // Make a volume entry on all underlying storage disks.
    for index in 0..local_drives.len() {
        let local_drive = local_drives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let before_state = before_state.clone();
        let after_state = after_state.clone();
        g.go(async move {
            let Some(local_drive) = local_drive else {
                before_state.lock()[index] = admin_types::DRIVE_STATE_OFFLINE.to_string();
                after_state.lock()[index] = admin_types::DRIVE_STATE_OFFLINE.to_string();
                return Err(StorageError::DiskNotFound.into());
            };

            before_state.lock()[index] = admin_types::DRIVE_STATE_OK.to_string();
            after_state.lock()[index] = admin_types::DRIVE_STATE_OK.to_string();

            if bucket == SYS_RESERVED_BUCKET {
                return Ok(());
            }

            let serr = local_drive.stat_vol(&ctx, bucket.clone()).await;
            if let Err(serr) = serr {
                if s3lite_errkit::has(&serr, &StorageError::DiskNotFound) {
                    before_state.lock()[index] = admin_types::DRIVE_STATE_OFFLINE.to_string();
                    after_state.lock()[index] = admin_types::DRIVE_STATE_OFFLINE.to_string();
                    return Err(serr);
                }
                if !s3lite_errkit::has(&serr, &StorageError::VolumeNotFound) {
                    before_state.lock()[index] = admin_types::DRIVE_STATE_CORRUPT.to_string();
                    after_state.lock()[index] = admin_types::DRIVE_STATE_CORRUPT.to_string();
                    return Err(serr);
                }

                before_state.lock()[index] = admin_types::DRIVE_STATE_MISSING.to_string();
                after_state.lock()[index] = admin_types::DRIVE_STATE_MISSING.to_string();

                return Err(serr);
            }
            Ok(())
        }, index);
    }

    let mut errs = g.wait().await;

    // Initialize heal result info
    let mut res = admin_types::HealResultItem {
        type_: admin_types::HEAL_ITEM_BUCKET,
        bucket: bucket.to_string(),
        disk_count: local_drives.len(),
        set_count: -1, // explicitly set an invalid value -1, for bucket heal scenario
        ..Default::default()
    };

    // mutate only if not a dry-run
    if options.dry_run {
        return Ok(res);
    }

    let before_state_v = before_state.lock().clone();
    for i in 0..before_state_v.len() {
        res.before.drives.push(admin_types::HealDriveInfo {
            uuid: String::new(),
            endpoint: local_drives[i].as_ref().unwrap().endpoint().string(),
            state: before_state_v[i].clone(),
        });
    }

    // check dangling and delete bucket only if its not a meta bucket
    if !sys_dirs.is_meta_bucket(bucket) && !is_all_buckets_not_found(&errs) && options.remove {
        let g = errgroup::with_n_errs(local_drives.len());
        for index in 0..local_drives.len() {
            let local_drive = local_drives[index].clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            g.go(async move {
                let local_drive = local_drive.ok_or_else(|| anyhow::Error::from(StorageError::DiskNotFound))?;
                let _ = local_drive.delete_vol(&ctx, bucket.clone(), false).await;
                Ok(())
            }, index);
        }

        g.wait().await;
    }

    // Create the lost volume only if its not marked for delete
    if !options.remove {
        // Initialize sync waitgroup.
        let g = errgroup::with_n_errs(local_drives.len());

        // Make a volume entry on all underlying storage disks.
        for index in 0..local_drives.len() {
            let local_drive = local_drives[index].clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let before_state = before_state.clone();
            let after_state = after_state.clone();
            let err_index = s3lite_errkit::share_slot(&mut errs[index]);
            g.go(async move {
                if before_state.lock()[index] == admin_types::DRIVE_STATE_MISSING {
                    let err = local_drive.unwrap().make_vol(&ctx, bucket.clone()).await;
                    if err.is_ok() {
                        after_state.lock()[index] = admin_types::DRIVE_STATE_OK.to_string();
                    }
                    return err;
                }
                err_index.map_or(Ok(()), Err)
            }, index);
        }

        g.wait().await;
    }

    let after_state_v = after_state.lock().clone();
    for i in 0..after_state_v.len() {
        res.after.drives.push(admin_types::HealDriveInfo {
            uuid: String::new(),
            endpoint: local_drives[i].as_ref().unwrap().endpoint().string(),
            state: after_state_v[i].clone(),
        });
    }
    Ok(res)
}

pub async fn get_bucket_info_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: BucketOptions, sys_dirs: &SysDirs) -> Result<BucketInfo> {
    let local_drives = drives.snapshot();

    let g = errgroup::with_n_errs(local_drives.len()).with_concurrency(32);
    let buckets_info: Arc<parking_lot::Mutex<Vec<BucketInfo>>> = Arc::new(parking_lot::Mutex::new(vec![BucketInfo::default(); local_drives.len()]));

    // Make a volume entry on all underlying storage disks.
    for index in 0..local_drives.len() {
        let local_drive = local_drives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let options = options.clone();
        let sys_dirs = sys_dirs.clone();
        let buckets_info = buckets_info.clone();
        g.go(async move {
            let Some(local_drive) = local_drive else { return Err(StorageError::DiskNotFound.into()) };
            let vol_info = match local_drive.stat_vol(&ctx, bucket.clone()).await {
                Err(error) => {
                    if options.deleted {
                        let dvi = local_drive.stat_vol(&ctx, (path_join(&[sys_dirs.meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, &bucket])).clone()).await;
                        match dvi {
                            Err(_derr) => return Err(error),
                            Ok(dvi) => {
                                buckets_info.lock()[index] = BucketInfo { name: bucket.clone(), deleted: dvi.created, ..Default::default() };
                                return Ok(());
                            }
                        }
                    }
                    return Err(error);
                }
                Ok(v) => v,
            };

            buckets_info.lock()[index] = BucketInfo { name: bucket.clone(), created: vol_info.created, ..Default::default() };
            Ok(())
        }, index);
    }

    let mut errs = g.wait().await;
    let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = BUCKET_OP_IGNORED_ERRS.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
    if let Some(error) = reduce_read_quorum_errs(ctx, &mut errs, &ignored, (local_drives.len() / 2) as i64) {
        return Err(error);
    }

    let buckets_info = buckets_info.lock().clone();
    let mut bucket_info = BucketInfo::default();
    for (i, error) in errs.iter().enumerate() {
        if error.is_none() {
            bucket_info = buckets_info[i].clone();
            break;
        }
    }

    Ok(bucket_info)
}

pub async fn make_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
    let local_drives = drives.snapshot();

    let g = errgroup::with_n_errs(local_drives.len()).with_concurrency(32);

    // Make a volume entry on all underlying storage disks.
    for index in 0..local_drives.len() {
        let local_drive = local_drives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let options = options.clone();
        g.go(async move {
            let Some(local_drive) = local_drive else { return Err(StorageError::DiskNotFound.into()) };
            let error = local_drive.make_vol(&ctx, bucket.clone()).await;
            if let Err(e) = &error
                && options.force_create && s3lite_errkit::has(e, &StorageError::VolumeExists) {
                    // No need to return error when force create was
                    // requested.
                    return Ok(());
                }
            error
        }, index);
    }

    let mut errs = g.wait().await;
    let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = BUCKET_OP_IGNORED_ERRS.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
    reduce_write_quorum_errs(ctx, &mut errs, &ignored, ((local_drives.len() / 2) + 1) as i64).map_or(Ok(()), Err)
}

pub async fn delete_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
    let local_drives = drives.snapshot();

    let g = errgroup::with_n_errs(local_drives.len()).with_concurrency(32);

    // Make a volume entry on all underlying storage disks.
    for index in 0..local_drives.len() {
        let local_drive = local_drives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let options = options.clone();
        g.go(async move {
            let Some(local_drive) = local_drive else { return Err(StorageError::DiskNotFound.into()) };
            local_drive.delete_vol(&ctx, bucket.clone(), options.force).await
        }, index);
    }

    let mut waited = g.wait().await;
    let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = BUCKET_OP_IGNORED_ERRS.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
    reduce_write_quorum_errs(ctx, &mut waited, &ignored, ((local_drives.len() / 2) + 1) as i64).map_or(Ok(()), Err)
}

/// The HTTP server of `app` (the slot is guarded like the object layer slot).
pub fn new_http_server_of(app: &AppState) -> Option<Arc<xhttp::Server>> {
    let _g = app.infra.obj_layer_mutex.read();
    app.life.http_server.read().clone()
}

pub fn set_http_server(app: &AppState, h: Option<Arc<xhttp::Server>>) {
    let _g = app.infra.obj_layer_mutex.write();
    *app.life.http_server.write() = h;
}

// multipartChecksumType returns the base checksum type recorded when a
// multipart upload was created. The boolean reports whether an algorithm was
// recorded at all.
pub fn multipart_checksum_type(metadata: &HashMap<String, String>) -> (hash::ChecksumType, bool) {
    let algorithm = metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default();
    if algorithm.is_empty() {
        return (hash::CHECKSUM_NONE, false);
    }
    let t = hash::new_checksum_type(&algorithm, &metadata.get(hash::SRV_MULTIPART_CHECKSUM_TYPE).cloned().unwrap_or_default());
    if !t.is_set() {
        return (t, true);
    }
    (t.base(), true)
}

// prepareMultipartChecksumReader validates a supplied part checksum algorithm,
// or installs a server-side hasher when the client omitted the optional
// checksum. It must run before compression or encryption can consume reader.
pub fn prepare_multipart_checksum_reader(reader: &hash::Reader, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<()> {
    let (want, ok) = multipart_checksum_type(metadata);
    if !ok {
        return Ok(());
    }

    let mut got = reader.content_crc_type();
    if !got.is_set() && reader.server_side_checksum_type().is_set() {
        got = reader.server_side_checksum_type();
    }
    if !want.is_set() || (got.is_set() && got.base() != want) {
        return Err(anyhow::Error::new(InvalidArgument {
            bucket: bucket.to_string(),
            object: object.to_string(),
            err: Some(anyhow!("checksum missing, want {:?}, got {:?}",
                metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default(), got.string()).into()),
            ..Default::default()
        }));
    }
    if !got.is_set() {
        reader.add_server_side_checksum_hasher(want);
    }
    Ok(())
}

// getClusterMetaInfo gets information of the current cluster and
// returns it.
// This is not a critical function, and it is allowed
// to fail with a ten seconds timeout, returning nil.
pub(crate) async fn get_cluster_meta_info(app: &'static AppState, ctx: &Ctx) -> Vec<u8> {
    let object_api = app.infra.objects.clone();
    if object_api.is_none() {
        return Vec::new();
    }
    let object_api = object_api.unwrap();

    // Add a ten seconds timeout because getting profiling data
    // is critical for debugging, in contrary to getting cluster info
    let ctx = ctx.with_timeout(Duration::from_secs(10)); let cancel = ctx.clone();
    let _cancel = scopeguard::guard((), |_| { cancel.cancel(); });

    let (result_tx, mut result_ch) = mpsc::channel::<admin_types::ClusterRegistrationInfo>(1); // TODO(port): unbuffered Go channel

    {
        let ctx = ctx.clone();
        tokio::spawn(async move {
            // defer xioutil.SafeClose(resultCh) -- closed when resultTx drops

            let mut ci = admin_types::ClusterRegistrationInfo::default();
            let runtime = &app.rt;
            ci.info.no_of_server_pools = runtime.endpoints.read().len() as i64;
            ci.info.no_of_servers = total_node_count(runtime);
            ci.info.srv_version = VERSION.to_string();

            // `si` is scoped so it is not kept alive across the later await points.
            {
                let si = object_api.storage_info(&ctx, false).await;

                ci.info.no_of_drives = si.disks.len() as i64;
                for disk in si.disks.iter() {
                    ci.info.total_drive_space += disk.total_space;
                    ci.info.used_drive_space += disk.used_space;
                }
            }

            let data_usage_info = load_data_usage_from_backend(&ctx.to_token(), object_api.clone()).await.unwrap_or_default();

            ci.used_capacity = data_usage_info.objects_total_size;
            ci.info.no_of_buckets = data_usage_info.buckets_count;
            ci.info.no_of_objects = data_usage_info.objects_total_count;

            ci.deployment_id = app.rt.deployment_id();
            ci.cluster_name = format!("{}-servers-{}-disks-{}", ci.info.no_of_servers, ci.info.no_of_drives, ci.info.srv_version);

            tokio::select! {
                _ = result_tx.send(ci) => {}
                _ = ctx.cancelled() => {
                    return;
                }
            }
        });
    }

    tokio::select! {
        _ = ctx.cancelled() => {
            Vec::new()
        }
        ci = result_ch.recv() => {
            let ci = ci.unwrap_or_default();
            // json.MarshalIndent(ci, "", "  ")
            match serde_json::to_vec_pretty(&ci) {
                Ok(out) => out,
                Err(err) => {
                    bug_log_if(&ctx, anyhow::Error::from(err), &[]);
                    Vec::new()
                }
            }
        }
    }
}

// Admin API errors
pub const ADMIN_UPDATE_UNEXPECTED_FAILURE: &str = "XMinioAdminUpdateUnexpectedFailure";

pub const ADMIN_UPDATE_URL_NOT_REACHABLE: &str = "XMinioAdminUpdateURLNotReachable";

pub const ADMIN_UPDATE_APPLY_FAILURE: &str = "XMinioAdminUpdateApplyFailure";

/// What a proxied request needs from the node it runs on: the proxy endpoints (`rt`) and the context of the request.
pub struct ProxyCtx<'a> {
    pub rt: &'a RuntimeState,
    pub ctx: &'a Ctx,
}

/// A reply of another node, as the proxy collected it.
pub struct ProxiedReply {
    pub status: i32,
    pub headers: ::http::HeaderMap,
    pub body: Vec<u8>,
}

/// What proxying a request to another node came to: whether it was sent there, whether that worked, and the reply of the
/// other node (with `returnErr` the error of a failed proxying is a reply as well).
#[derive(Default)]
pub struct Proxied {
    pub proxied: bool,
    pub success: bool,
    pub reply: Option<ProxiedReply>,
}

pub(crate) async fn proxy_request_by_token(pc: &ProxyCtx<'_>, call: (&ReqHead, &Bytes), token: &str, return_err: bool) -> (String, Proxied) {
    let (sub_token, node_index) = parse_request_token(token);
    if node_index < 0 {
        return (sub_token, Proxied::default());
    }
    (sub_token, proxy_request_by_node_index(pc, call, node_index, return_err).await)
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







pub(crate) static ETAG_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new("\"*?([^\"]*?)\"*?$").unwrap());


pub(crate) async fn proxy_request_by_node_index(pc: &ProxyCtx<'_>, call: (&ReqHead, &Bytes), index: i32, return_err: bool) -> Proxied {
    let endpoint = usize::try_from(index).ok().and_then(|i| pc.rt.proxy_endpoints.read().get(i).cloned());
    let Some(ep) = endpoint.filter(|ep| !ep.is_local) else {
        return Proxied::default();
    };
    let (success, reply) = proxy_request(pc, call.0, call.1, ep, return_err).await;
    Proxied { proxied: true, success, reply }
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
    let mut err: Option<Error> = None;
    for envfile in ["/.dockerenv", "/run/.containerenv"] {
        match std::fs::metadata(envfile) {
            Ok(_) => {
                return true;
            }
            Err(e) => {
                err = Some(e.into());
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

// IsDCOS returns true if s3.lite is running in DCOS.
pub(crate) fn is_dcos() -> bool {
    // http://mesos.apache.org/documentation/latest/docker-containerizer/
    // Mesos docker containerizer sets this value
    !env::get_value("MESOS_CONTAINER_NAME", "").is_empty()
}

// IsKubernetes returns true if s3.lite is running in kubernetes.
pub fn is_kubernetes() -> bool {
    // Kubernetes env used to validate if we are
    // indeed running inside a kubernetes pod
    // is KUBERNETES_SERVICE_HOST
    // https://github.com/kubernetes/kubernetes/blob/master/pkg/kubelet/kubelet_pods.go#L541
    !env::get_value("KUBERNETES_SERVICE_HOST", "").is_empty()
}

// IsBOSH returns true if s3.lite is deployed from a bosh package
pub(crate) fn is_bosh() -> bool {
    // "/var/vcap/bosh" exists in BOSH deployed instance.
    let res = std::fs::metadata("/var/vcap/bosh");
    let err: Option<Error> = res.err().map(std::convert::Into::into);
    if err.as_ref().is_some_and(os_is_not_exist) {
        return false;
    }

    // Log error, as we will not propagate it to caller
    internal_log_if(&GLOBAL_CONTEXT, err.as_ref(), &[]);

    err.is_none()
}

// s3.lite Helm chart uses DownwardAPIFile to write pod label info to /podinfo/labels
// More info: https://kubernetes.io/docs/tasks/inject-data-application/downward-api-volume-expose-pod-information/#store-pod-fields
// Check if this is Helm package installation and report helm chart version
pub(crate) fn get_helm_version(helm_info_file_path: &str) -> String {
    // Read the file exists.
    let helm_info_file = match open(&s3lite_xl_storage::host::DefaultXlStorageHost::new(), helm_info_file_path) {
        Ok(f) => f,
        Err(error) => {
            // Log errors and return "" as s3.lite can be deployed
            // without Helm charts as well.
            if !os_is_not_exist(&error) {
                let req_info = Arc::new(logger::ReqInfo::default());
                req_info.append_tags("helmInfoFilePath", helm_info_file_path);
                let ctx = logger::set_req_info(&GLOBAL_CONTEXT, req_info);
                internal_log_if(&ctx, Some(&error), &[]);
            }
            return String::new();
        }
    };
    // defer helmInfoFile.Close()
    let scanner = std::io::BufReader::new(helm_info_file);
    for line in scanner.lines() {
        let Ok(line) = line else { break };
        if line.contains("chart=") {
            let helm_chart_version = line.strip_prefix("chart=").unwrap_or(&line);
            // remove quotes from the chart version
            return helm_chart_version.trim_matches('"').to_string();
        }
    }

    String::new()
}

// IsSourceBuild - returns if this binary is a non-official build from
// source code.
pub(crate) fn is_source_build() -> bool {
    let error = srv_version_to_release_time(VERSION).err();
    error.is_some()
}

// IsPCFTile returns if server is running in PCF
pub(crate) fn is_pcf_tile() -> bool {
    !env::get_value("S3LITE_PCF_TILE_VERSION", "").is_empty()
}

pub static GET_LOCKS_RPC: LazyLock<grid::SingleHandler<grid::MSS, LocalLockMap>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, LocalLockMap>(grid::HANDLER_GET_LOCKS, Arc::new(grid::new_mss), Arc::new(LocalLockMap::default)));

pub static GET_METRICS_RPC: LazyLock<grid::SingleHandler<grid::URLValues, grid::JSON<RealtimeMetrics>>> = LazyLock::new(|| grid::new_single_handler::<grid::URLValues, grid::JSON<RealtimeMetrics>>(grid::HANDLER_GET_METRICS, Arc::new(grid::new_url_values), Arc::new(|| ADMIN_TYPES_REALTIME_METRICS.new_json())));

pub static GET_SR_METRICS_RPC: LazyLock<grid::SingleHandler<grid::MSS, SRMetricsSummary>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, SRMetricsSummary>(grid::HANDLER_GET_SR_METRICS, Arc::new(grid::new_mss), Arc::new(SRMetricsSummary::default)));

pub static GET_METACACHE_LISTING_RPC: LazyLock<grid::SingleHandler<ListPathOptions, Metacache>> = LazyLock::new(|| grid::new_single_handler::<ListPathOptions, Metacache>(grid::HANDLER_GET_METACACHE_LISTING, Arc::new(ListPathOptions::default), Arc::new(Metacache::default)));

pub static UPDATE_METACACHE_LISTING_RPC: LazyLock<grid::SingleHandler<Metacache, Metacache>> = LazyLock::new(|| grid::new_single_handler::<Metacache, Metacache>(grid::HANDLER_UPDATE_METACACHE_LISTING, Arc::new(Metacache::default), Arc::new(Metacache::default)));

pub static GET_RESOURCE_METRICS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::Array<MetricV2>>(grid::HANDLER_GET_RESOURCE_METRICS, Arc::new(grid::new_mss), Arc::new(|| AO_METRICS_GROUP.new())));

pub static GET_PEER_METRICS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::Array<MetricV2>>(grid::HANDLER_GET_PEER_METRICS, Arc::new(grid::new_mss), Arc::new(|| AO_METRICS_GROUP.new())));

pub static GET_PEER_BUCKET_METRICS_RPC: LazyLock<grid::SingleHandler<grid::MSS, grid::Array<MetricV2>>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, grid::Array<MetricV2>>(grid::HANDLER_GET_PEER_BUCKET_METRICS, Arc::new(grid::new_mss), Arc::new(|| AO_METRICS_GROUP.new())));

// Request -> Response RPC calls
pub static GET_LAST_DAY_TIER_STATS_RPC: LazyLock<grid::SingleHandler<grid::MSS, DailyAllTierStats>> = LazyLock::new(|| grid::new_single_handler::<grid::MSS, DailyAllTierStats>(grid::HANDLER_GET_LAST_DAY_TIER_STATS, Arc::new(grid::new_mss), Arc::new(DailyAllTierStats::default)));

pub static ADMIN_TYPES_REALTIME_METRICS: LazyLock<Arc<grid::JSONPool<RealtimeMetrics>>> = LazyLock::new(grid::new_json_pool::<RealtimeMetrics>);

// The typed handler definitions whose payload types live in s3lite-types / s3lite-admin-types moved to s3lite-rpc-client
// (cmd::peer_rest_client::part_00_handlers, re-exported through the cmd namespace); the ones below name root-only types.
// Types & Wrappers
pub static AO_METRICS_GROUP: LazyLock<Arc<grid::ArrayOf<MetricV2>>> = LazyLock::new(|| grid::new_array_of(MetricV2::default));

// srvVersionToReleaseTime - parses a standard official release
// s3.lite version string.
//
// An official binary's version string is the release time formatted
// with RFC3339 (in UTC) - e.g. `2017-09-29T19:16:56Z`
pub fn srv_version_to_release_time(version: &str) -> Result<Timestamp> {
    Ok(Timestamp(DateTime::parse_from_rfc3339(version)?.with_timezone(&Utc))) // time.Parse(time.RFC3339, version)
}

// Grid payload codecs of the service types (the transport crate owns `RoundTripper` but must not name these types).
crate::impl_round_tripper_msgp!(
    LockRequesterInfo,
    MetricV2,
    SRMetricsSummary,
    DailyAllTierStats,
);

// realtimeMetrics is not ported to a Go-compatible msgp codec yet: rmp-serde named maps (fine between Rust nodes;
// the admin `metrics` stream and getMetricsRPC carry it as JSON, see tests/golden_peer_vectors.rs).
crate::impl_round_tripper_serde!(RealtimeMetrics);

pub use s3lite_types::reloc::misc::get_url_scheme;

pub static ORCHESTRATED: LazyLock<bool> = LazyLock::new(|| is_kubernetes() || is_docker());
