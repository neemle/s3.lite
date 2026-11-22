//! Items that the Go package keeps in handler files (`api_router`, `common_main`, `server_main`, the per-bucket-config
//! handlers, ...) but that the services need: relocated here so the services never depend on the inbound crate.
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::cmd::BucketOptions;
use bytes::Bytes;
use s3lite_service_core::cmd::COMMIT_ID;
use s3lite_service_core::cmd::DELETED_BUCKETS_PREFIX;
use crate::DailyAllTierStats;
use s3lite_ports::cmd::DeleteBucketOptions;
use s3lite_types::reloc::usage::DeletedObject;
use serde::Deserialize;
use s3lite_types::cmd::Endpoint;
use anyhow::Error;
use s3lite_event_notification::EventArgs;
use s3lite_ports::cmd::ExpirationOptions;
use s3lite_sysio::fsmode::FileMode;
use s3lite_service_core::cmd::ILM_EXPIRY;
use crate::IlmExpiryReport;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_SCANNER;
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_ports::cmd::LocalDrives;
use s3lite_service_core::cmd::LocalLockMap;
use s3lite_service_core::cmd::LockRequesterInfo;
use s3lite_service_core::cmd::MAX_DELETE_LIST;
use s3lite_ports::cmd::MakeBucketOptions;
use crate::MetricV2;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::usage::ObjectToDelete;
use s3lite_service_core::cmd::RELEASE_TAG;
use s3lite_service_core::cmd::RealtimeMetrics;
use s3lite_service_core::cmd::ReqHead;
use anyhow::Result;
use s3lite_service_core::cmd::SRMetricsSummary;
use s3lite_service_core::cmd::SRV_UA_NAME;
use serde::Serialize;
use s3lite_types::cmd::StorageError;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_service_core::cmd::VERSION;
use s3lite_types::cmd::VolInfo;
use anyhow::anyhow;
use crate::audit_log_lifecycle;
use s3lite_service_core::cmd::bucket_op_ignored_errs;
use s3lite_service_core::cmd::fan_out_all;
use s3lite_service_core::cmd::internal_log_if;
use s3lite_service_core::cmd::is_all_buckets_not_found;
use s3lite_service_core::cmd::is_docker;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_service_core::cmd::is_kubernetes;
use crate::list_all_buckets;
use crate::list_deleted_buckets;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use s3lite_xl_storage::cmd::open;
use s3lite_types::cmd::os_is_not_exist;
use s3lite_service_core::cmd::parse_request_token;
use crate::proxy_request;
use s3lite_erasure::cmd::reduce_read_quorum_errs;
use s3lite_erasure::cmd::reduce_write_quorum_errs;
use s3lite_event_notification::send_event_to;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_time::Timestamp;
use chrono::DateTime;
use chrono::Utc;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3client;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use crate::internal::config;
use crate::internal::event;
use s3lite_grid::internal::grid;
use s3lite_hash::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::logger;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_kernel::pkg::env;
use s3lite_kernel::pkg::sync::errgroup;
use std::sync::LazyLock;
use regex::Regex;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::Arc;





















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





pub const STS_REQUEST_BODY_LIMIT: i64 = 10 * (1 << 20); // 10 MiB





// When an upload exceeds encryptBufferThreshold ...
pub const ENCRYPT_BUFFER_THRESHOLD: i64 = 1 << 20;

// add an input buffer of this size.
pub const ENCRYPT_BUFFER_SIZE: i64 = 1 << 20;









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

/// One batch of noncurrent-version expiries of a bucket: the lifecycle events that decided them and where the outcome goes.
struct ExpiryBatch<'a> {
    app: &'a AppState,
    bucket: &'a str,
    events: &'a [lifecycle::Event],
}

impl ExpiryBatch<'_> {
    // Only a completed delete, or one confirmed already absent, is a removal. After a refusal, a quorum, configuration or
    // any other error the version may remain; never announce it as removed. Report it as not done; the next scan
    // re-evaluates it.
    fn report_not_done(&self, index: usize, target: &ObjectToDelete, error: &Error) {
        let object_info = ObjectInfo {
            bucket: self.bucket.to_string(),
            name: target.object_name.clone(),
            version_id: target.version_id.clone(),
            ..Default::default()
        };
        let trace_fn = self.app.ilm.lifecycle_sys.trace(object_info.clone());
        let log_id = format!("noncurrent-expiry{}", object_info.name);
        IlmExpiryReport {
            app: self.app,
            ctx: &GLOBAL_CONTEXT,
            object: &object_info,
            event: self.events[index].clone(),
            source: LC_EVENT_SRC_SCANNER,
            log_id: &log_id,
            trace_fn: &|event: &str, metadata: HashMap<String, String>, trace_error: Option<&Error>| trace_fn(event, Some(metadata), trace_error),
        }
        .report_not_done(error);
    }

    /// Audits and announces the removal of one version; `error` is the tolerated error of a version that was already gone.
    fn announce_removed(&self, index: usize, deleted: &DeletedObject, error: Option<&Error>) {
        let object_info = ObjectInfo {
            bucket: self.bucket.to_string(),
            name: deleted.object_name.clone(),
            version_id: deleted.version_id.clone(),
            ..Default::default()
        };
        let trace_fn: Arc<dyn Fn(&str, Option<HashMap<String, String>>, Option<&Error>) + Send + Sync> = Arc::from(self.app.ilm.lifecycle_sys.trace(object_info.clone()));
        let tags = new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, self.events[index].clone()).tags();

        // Send audit for the lifecycle delete operation
        audit_log_lifecycle(&self.app.rt, &GLOBAL_CONTEXT, object_info, (ILM_EXPIRY, tags), trace_fn);

        let mut event_args = EventArgs {
            event_name: event::OBJECT_REMOVED_DELETE,
            bucket_name: self.bucket.to_string(),
            object: ObjectInfo {
                name: deleted.object_name.clone(),
                version_id: deleted.version_id.clone(),
                ..Default::default()
            },
            user_agent: "Internal: [ILM-Expiry]".to_string(),
            host: self.app.rt.local_node_name.read().clone(),
            ..Default::default()
        };
        if let Some(error) = error {
            event_args.resp_elements = HashMap::from([(
                "error".to_string(),
                format!("failed to delete {}({}), with error {}", deleted.object_name, deleted.version_id, error),
            )]);
        }
        send_event_to(self.app, event_args);
    }

    async fn delete_chunk(&self, object_layer: &dyn ObjectLayer, targets: &[ObjectToDelete]) {
        let versioning = self.app.buckets.bucket_versioning_sys.get_value(self.bucket).await.unwrap_or_default();
        let options = ObjectOptions {
            prefix_enabled_fn: Some({
                let versioning = versioning.clone();
                Arc::new(move |prefix: &str| versioning.prefix_enabled(prefix))
            }),
            version_suspended: versioning.suspended(),
            expiration: ExpirationOptions { expire: true, ..Default::default() },
            ..Default::default()
        };
        let (deleted, errs) = object_layer.delete_objects(&GLOBAL_CONTEXT, self.bucket, targets.to_vec(), options).await;
        self.settle(targets, &deleted, &errs);
    }

    /// Reports what the object layer answered for each version of a chunk: a removal, or one that is not done.
    fn settle(&self, targets: &[ObjectToDelete], deleted: &[DeletedObject], errs: &[Option<Error>]) {
        for (index, deleted_object) in deleted.iter().enumerate() {
            match errs[index].as_ref() {
                Some(error) if !is_err_object_not_found(error) && !is_err_version_not_found(error) => self.report_not_done(index, &targets[index], error),
                error => self.announce_removed(index, deleted_object, error),
            }
        }
    }
}

pub async fn delete_object_versions(
    app: &AppState,
    object_layer: &dyn ObjectLayer,
    bucket: &str,
    targets: Vec<ObjectToDelete>,
    lc_event: &[lifecycle::Event],
) {
    let batch = ExpiryBatch { app, bucket, events: lc_event };
    for chunk in targets.chunks(MAX_DELETE_LIST as usize) {
        batch.delete_chunk(object_layer, chunk).await;
    }
}

pub const HEALTH_CHECK_READINESS_PATH: &str = "/ready";








/// The user agent text, appended piece by piece.
#[derive(Default)]
struct UserAgent {
    text: String,
}

impl UserAgent {
    fn push(&mut self, separator: &str, value: &str) {
        self.text.push_str(separator);
        self.text.push_str(value);
    }

    /// Appends the value of the environment variable, when it is set.
    fn push_env(&mut self, separator: &str, variable: &str) {
        let value = env::get_value(variable, "");
        if !value.is_empty() {
            self.push(separator, &value);
        }
    }

    /// The platform and the kind of deployment s3.lite runs in.
    fn push_platform(&mut self, mode: &str) {
        self.push(SRV_UA_NAME, " (");
        self.push("", std::env::consts::OS);
        self.push("; ", std::env::consts::ARCH);
        if !mode.is_empty() {
            self.push("; ", mode);
        }
        let deployments = [(is_dcos(), "dcos"), (is_kubernetes(), "kubernetes"), (is_docker(), "docker"), (is_bosh(), "bosh"), (is_source_build(), "source")];
        for (active, name) in deployments {
            if active {
                self.push("; ", name);
            }
        }
    }

    /// The versions of the orchestration that deployed s3.lite (`helm_info_file` holds the labels of the pod).
    fn push_orchestration_versions(&mut self, helm_info_file: &str) {
        if is_dcos() {
            // On DC/OS environment try to the get universe package version.
            self.push_env(" universe-", "MARATHON_APP_LABEL_DCOS_PACKAGE_VERSION");
        }
        if is_kubernetes() {
            // In Kubernetes environment, try to fetch the helm package version
            let helm_chart_version = get_helm_version(helm_info_file);
            if !helm_chart_version.is_empty() {
                self.push(" helm-", &helm_chart_version);
            }
            // In Kubernetes environment, try to fetch the Operator, VSPHERE plugin version
            self.push_env(" operator-", "S3LITE_OPERATOR_VERSION");
            self.push_env(" vsphere-plugin-", "S3LITE_VSPHERE_PLUGIN_VERSION");
        }
        if is_pcf_tile() {
            self.push_env(" pcf-tile-", "S3LITE_PCF_TILE_VERSION");
        }
    }

    fn push_cpu(&mut self, cpu: Option<host_stats::CpuModel>) {
        if let Some(cpu) = cpu {
            self.push(
                " CPU ",
                &format!(
                    "(total_cpus:{}, total_cores:{}; vendor:{}; family:{}; model:{}; stepping:{}; model_name:{})",
                    cpu.total_cpus, cpu.total_cores, cpu.vendor, cpu.family, cpu.model, cpu.stepping, cpu.model_name
                ),
            );
        }
    }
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
    archive: Option<zip::ZipWriter<zip::write::StreamWriter<Box<dyn std::io::Write + Send>>>>,
}

fn zip_entry_options(mode: u32, mtime: Timestamp) -> zip::write::SimpleFileOptions {
    let part = |value: u32| u8::try_from(value).unwrap_or(0);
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
    pub fn new(sink: Box<dyn std::io::Write + Send>) -> ZipOut {
        ZipOut { archive: Some(zip::ZipWriter::new_stream(sink)) }
    }

    /// add writes one entry (a name that ends in a slash is a directory).
    pub fn add(&mut self, name: &str, mode: u32, mtime: Timestamp, content: &mut dyn std::io::Read) -> Result<()> {
        let options = zip_entry_options(mode, mtime);
        let archive = self.archive.as_mut().ok_or_else(|| anyhow!("zip: writer closed"))?;
        if name.ends_with('/') {
            archive.add_directory(name, options)?;
            return Ok(());
        }
        archive.start_file(name, options)?;
        std::io::copy(content, archive)?;
        Ok(())
    }

    pub fn close(&mut self) -> Result<()> {
        if let Some(archive) = self.archive.take() {
            archive.finish()?;
        }
        Ok(())
    }
}

/// ZipIn is an uploaded zip held in memory (bucket metadata and IAM imports).
pub struct ZipIn {
    archive: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
}

impl ZipIn {
    pub fn new(data: Vec<u8>) -> Result<ZipIn> {
        Ok(ZipIn { archive: zip::ZipArchive::new(std::io::Cursor::new(data))? })
    }

    pub fn names(&self) -> Vec<String> {
        self.archive.file_names().flatten().map(std::borrow::Cow::into_owned).collect()
    }

    /// open returns the named entry; a missing one is an `io::ErrorKind::NotFound` error.
    pub fn open(&mut self, name: &str) -> Result<zip::read::ZipFile<'_, std::io::Cursor<Vec<u8>>>> {
        self.archive.by_name(name).map_err(|error| match error {
            zip::result::ZipError::FileNotFound => std::io::Error::new(std::io::ErrorKind::NotFound, format!("open {name}: file does not exist")).into(),
            error => anyhow::Error::from(error),
        })
    }

    pub fn size(&mut self, name: &str) -> i64 {
        self.open(name).map_or(0, |f| f.size() as i64)
    }
}



/// Runs `call` on every target that is present, each on its own task (`concurrency` caps how many run at once, 0 means
/// no cap), and returns what the calls produced next to their errors. An absent target fails with `offline` and leaves
/// the default output.
pub async fn fan_out_to<Target, Output, Call, Pending>(targets: &[Option<Target>], offline: fn() -> Error, concurrency: usize, call: Call) -> (Vec<Output>, Vec<Option<Error>>)
where
    Target: Clone,
    Output: Default + Send + 'static,
    Call: Fn(Target) -> Pending,
    Pending: std::future::Future<Output = Result<Output>> + Send + 'static,
{
    fan_out_all(targets, concurrency, |target| {
        let pending = target.clone().map(&call);
        async move { pending.ok_or_else(offline)?.await }
    })
    .await
}



fn disk_not_found() -> Error {
    StorageError::DiskNotFound.into()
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
        let mut bucket_info = BucketInfo { name: vol_info.name.clone(), created: vol_info.created, ..Default::default() };
        if let Some(deleted_info) = deleted_buckets.get(&vol_info.name) {
            bucket_info.deleted = deleted_info.created;
        }
        buckets.push(bucket_info);
    }

    for entry in deleted_buckets.iter() {
        let deleted_info = entry.value();
        if !heal_buckets.contains_key(&deleted_info.name) {
            buckets.push(BucketInfo { name: deleted_info.name.clone(), deleted: deleted_info.created, ..Default::default() });
        }
    }

    Ok(buckets)
}

/// The state a drive reports for a bucket heal, from what looking the bucket up on it returned.
fn bucket_drive_state(lookup_error: Option<&Error>) -> &'static str {
    match lookup_error {
        None => admin_types::DRIVE_STATE_OK,
        Some(error) if s3lite_errkit::has(error, &StorageError::DiskNotFound) => admin_types::DRIVE_STATE_OFFLINE,
        Some(error) if !s3lite_errkit::has(error, &StorageError::VolumeNotFound) => admin_types::DRIVE_STATE_CORRUPT,
        Some(_) => admin_types::DRIVE_STATE_MISSING,
    }
}

fn heal_drive_infos(local_drives: &[Option<Arc<dyn StorageAPI>>], states: &[&str]) -> Vec<admin_types::HealDriveInfo> {
    local_drives
        .iter()
        .zip(states)
        .map(|(local_drive, state)| admin_types::HealDriveInfo {
            uuid: String::new(),
            endpoint: local_drive.as_ref().unwrap().endpoint().string(),
            state: (*state).to_string(),
        })
        .collect()
}

/// Makes the bucket on the drives that miss it; returns the state of every drive afterwards.
async fn recreate_missing_bucket<'a>(local_drives: &[Option<Arc<dyn StorageAPI>>], ctx: &Ctx, bucket: &str, before_state: &[&'a str]) -> Vec<&'a str> {
    let missing_drives: Vec<Option<Arc<dyn StorageAPI>>> = local_drives.iter().zip(before_state).map(|(local_drive, state)| local_drive.clone().filter(|_| *state == admin_types::DRIVE_STATE_MISSING)).collect();
    let (_, make_errs) = fan_out_to(&missing_drives, disk_not_found, 0, |local_drive| {
        let (ctx, bucket) = (ctx.clone(), bucket.to_string());
        async move { local_drive.make_vol(&ctx, bucket).await }
    }).await;
    let mut after_state = before_state.to_vec();
    for (index, make_error) in make_errs.iter().enumerate() {
        if missing_drives[index].is_some() && make_error.is_none() {
            after_state[index] = admin_types::DRIVE_STATE_OK;
        }
    }
    after_state
}

/// Looks the bucket up on every drive: the state each drive reports for it, and the errors of the lookups.
async fn look_up_bucket(local_drives: &[Option<Arc<dyn StorageAPI>>], ctx: &Ctx, bucket: &str) -> (Vec<&'static str>, Vec<Option<Error>>) {
    let (_, lookup_errs) = fan_out_to(local_drives, disk_not_found, 0, |local_drive| {
        let (ctx, bucket) = (ctx.clone(), bucket.to_string());
        async move {
            if bucket == SYS_RESERVED_BUCKET {
                return Ok(());
            }
            local_drive.stat_vol(&ctx, bucket).await.map(drop)
        }
    }).await;
    let states = lookup_errs.iter().map(|lookup_error| bucket_drive_state(lookup_error.as_ref())).collect();
    (states, lookup_errs)
}

/// Deletes the bucket on every drive, ignoring what the drives answer.
async fn delete_bucket_on_drives(local_drives: &[Option<Arc<dyn StorageAPI>>], ctx: &Ctx, bucket: &str) {
    fan_out_to(local_drives, disk_not_found, 0, |local_drive| {
        let (ctx, bucket) = (ctx.clone(), bucket.to_string());
        async move {
            let _ = local_drive.delete_vol(&ctx, bucket, false).await;
            Ok(())
        }
    }).await;
}

pub async fn heal_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts, sys_dirs: &SysDirs) -> Result<admin_types::HealResultItem> {
    let local_drives = drives.snapshot();
    let (before_state, lookup_errs) = look_up_bucket(&local_drives, ctx, bucket).await;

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
    res.before.drives = heal_drive_infos(&local_drives, &before_state);

    // check dangling and delete bucket only if its not a meta bucket
    if !sys_dirs.is_meta_bucket(bucket) && !is_all_buckets_not_found(&lookup_errs) && options.remove {
        delete_bucket_on_drives(&local_drives, ctx, bucket).await;
    }

    // Create the lost volume only if its not marked for delete
    let after_state = if options.remove { before_state.clone() } else { recreate_missing_bucket(&local_drives, ctx, bucket, &before_state).await };
    res.after.drives = heal_drive_infos(&local_drives, &after_state);
    Ok(res)
}

/// Stats the bucket on one drive; with `options.deleted` a bucket that is gone is looked up among the deleted ones.
async fn stat_bucket_on_drive(local_drive: &Arc<dyn StorageAPI>, ctx: &Ctx, bucket: &str, options: &BucketOptions, sys_dirs: &SysDirs) -> Result<BucketInfo> {
    let lookup_error = match local_drive.stat_vol(ctx, bucket.to_string()).await {
        Ok(vol_info) => return Ok(BucketInfo { name: bucket.to_string(), created: vol_info.created, ..Default::default() }),
        Err(lookup_error) => lookup_error,
    };
    if !options.deleted {
        return Err(lookup_error);
    }
    let deleted_path = path_join(&[sys_dirs.meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, bucket]);
    match local_drive.stat_vol(ctx, deleted_path).await {
        Ok(vol_info) => Ok(BucketInfo { name: bucket.to_string(), deleted: vol_info.created, ..Default::default() }),
        Err(_) => Err(lookup_error),
    }
}

pub async fn get_bucket_info_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: BucketOptions, sys_dirs: &SysDirs) -> Result<BucketInfo> {
    let local_drives = drives.snapshot();

    // Stat the bucket on all underlying storage disks.
    let (buckets_info, mut errs) = fan_out_to(&local_drives, disk_not_found, 32, |local_drive| {
        let (ctx, bucket, options, sys_dirs) = (ctx.clone(), bucket.to_string(), options.clone(), sys_dirs.clone());
        async move { stat_bucket_on_drive(&local_drive, &ctx, &bucket, &options, &sys_dirs).await }
    }).await;
    if let Some(error) = reduce_read_quorum_errs(ctx, &mut errs, &bucket_op_ignored_errs(), (local_drives.len() / 2) as i64) {
        return Err(error);
    }

    Ok(errs.iter().position(Option::is_none).map(|index| buckets_info[index].clone()).unwrap_or_default())
}

pub async fn make_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
    let local_drives = drives.snapshot();

    // Make a volume entry on all underlying storage disks.
    let (_, mut errs) = fan_out_to(&local_drives, disk_not_found, 32, |local_drive| {
        let (ctx, bucket, options) = (ctx.clone(), bucket.to_string(), options.clone());
        async move {
            match local_drive.make_vol(&ctx, bucket).await {
                // No need to return error when force create was requested.
                Err(error) if options.force_create && s3lite_errkit::has(&error, &StorageError::VolumeExists) => Ok(()),
                result => result,
            }
        }
    }).await;
    reduce_write_quorum_errs(ctx, &mut errs, &bucket_op_ignored_errs(), ((local_drives.len() / 2) + 1) as i64).map_or(Ok(()), Err)
}

pub async fn delete_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
    let local_drives = drives.snapshot();

    let (_, mut errs) = fan_out_to(&local_drives, disk_not_found, 32, |local_drive| {
        let (ctx, bucket, force) = (ctx.clone(), bucket.to_string(), options.force);
        async move { local_drive.delete_vol(&ctx, bucket, force).await }
    }).await;
    reduce_write_quorum_errs(ctx, &mut errs, &bucket_op_ignored_errs(), ((local_drives.len() / 2) + 1) as i64).map_or(Ok(()), Err)
}

/// The HTTP server of `app` (the slot is guarded like the object layer slot).
pub fn new_http_server_of(app: &AppState) -> Option<Arc<xhttp::Server>> {
    let _g = app.infra.obj_layer_mutex.read();
    app.life.http_server.read().clone()
}

pub fn set_http_server(app: &AppState, server: Option<Arc<xhttp::Server>>) {
    let _g = app.infra.obj_layer_mutex.write();
    *app.life.http_server.write() = server;
}

// multipartChecksumType returns the base checksum type recorded when a
// multipart upload was created. The boolean reports whether an algorithm was
// recorded at all.
pub fn multipart_checksum_type(metadata: &HashMap<String, String>) -> (hash::ChecksumType, bool) {
    let algorithm = metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default();
    if algorithm.is_empty() {
        return (hash::CHECKSUM_NONE, false);
    }
    let checksum_type = hash::new_checksum_type(&algorithm, &metadata.get(hash::SRV_MULTIPART_CHECKSUM_TYPE).cloned().unwrap_or_default());
    if !checksum_type.is_set() {
        return (checksum_type, true);
    }
    (checksum_type.base(), true)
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

pub async fn proxy_request_by_token(pc: &ProxyCtx<'_>, call: (&ReqHead, &Bytes), token: &str, return_err: bool) -> (String, Proxied) {
    let (sub_token, node_index) = parse_request_token(token);
    if node_index < 0 {
        return (sub_token, Proxied::default());
    }
    (sub_token, proxy_request_by_node_index(pc, call, node_index, return_err).await)
}








pub static ETAG_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new("\"*?([^\"]*?)\"*?$").unwrap());


pub async fn proxy_request_by_node_index(pc: &ProxyCtx<'_>, call: (&ReqHead, &Bytes), index: i32, return_err: bool) -> Proxied {
    let endpoint = usize::try_from(index).ok().and_then(|i| pc.rt.proxy_endpoints.read().get(i).cloned());
    let Some(ep) = endpoint.filter(|ep| !ep.is_local) else {
        return Proxied::default();
    };
    let (success, reply) = proxy_request(pc, call.0, call.1, ep, return_err).await;
    Proxied { proxied: true, success, reply }
}



// IsDCOS returns true if s3.lite is running in DCOS.
pub fn is_dcos() -> bool {
    // http://mesos.apache.org/documentation/latest/docker-containerizer/
    // Mesos docker containerizer sets this value
    !env::get_value("MESOS_CONTAINER_NAME", "").is_empty()
}


// IsBOSH returns true if s3.lite is deployed from a bosh package
pub fn is_bosh() -> bool {
    // "/var/vcap/bosh" exists in BOSH deployed instance.
    bosh_marker_present("/var/vcap/bosh")
}

// Whether the marker file of a BOSH deployed instance exists; an error other than a missing file is logged and counts as no.
fn bosh_marker_present(marker: &str) -> bool {
    let res = std::fs::metadata(marker);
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
pub fn get_helm_version(helm_info_file_path: &str) -> String {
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
pub fn is_source_build() -> bool {
    let error = srv_version_to_release_time(VERSION).err();
    error.is_some()
}

// IsPCFTile returns if server is running in PCF
pub fn is_pcf_tile() -> bool {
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
s3lite_grid::impl_round_tripper_msgp!(
    LockRequesterInfo,
    MetricV2,
    SRMetricsSummary,
    DailyAllTierStats,
);

// realtimeMetrics is not ported to a Go-compatible msgp codec yet: rmp-serde named maps (fine between Rust nodes;
// the admin `metrics` stream and getMetricsRPC carry it as JSON, see tests/golden_peer_vectors.rs).
s3lite_grid::impl_round_tripper_serde!(RealtimeMetrics);

pub use s3lite_types::reloc::misc::get_url_scheme;


#[cfg(test)]
pub mod tests;
