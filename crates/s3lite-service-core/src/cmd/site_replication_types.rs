//! The vocabulary of site replication that the rest of the core names (error constructors, state and statistics values,
//! the replicator service-account constant, the heal schedule) without depending on the site replication service, which is
//! the crate `s3lite-site-repl`.
#![warn(unused_must_use)]
use anyhow::{Result, anyhow};
use crate::cmd::{host, msgp};
use crate::cmd::app_state::{AppState, iam, infra};
use crate::cmd::hub_ports::{
    NotificationRules, PoolDecommissionControl, RemoteTargetAdministration, RemoteTargetHealth,
    ReplicationStatsUpdates, ReplicationWorkers, SiteReplicationDiagnostics, SiteReplicationState,
    TierConfigEditing,
};
use crate::cmd::logging::{repl_log_if, repl_log_once_if};
use crate::cmd::lowered::url;
use crate::cmd::replication_types::{
    EpHealth, RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_PENDING, RESYNC_STARTED,
    ReplStat, ResyncOpts, ResyncStatusType, TargetReplicationResyncStatus,
};
use crate::cmd::site_client::SiteClient;
use crate::internal::config;
use s3lite_admin_types::ProxyMetric;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_bucket_types::bucket_config_names::BUCKET_VERSIONING_CONFIG;
use s3lite_bucket_types::bucket_meta_ports::{
    BucketConfigUpdates, BucketMetadataRefresh, BucketMetadataRegistry, BucketMetadataStore,
    BucketVersioningQueries,
};
use s3lite_bucket_types::bucket_meta_types::{
    BucketMetadata, ENABLED_BUCKET_VERSIONING_CONFIG, local_bucket_config_updated_at,
};
use s3lite_bucket_types::config_documents::{read_config, save_config};
use s3lite_crypto::internal::crypto::Type;
use s3lite_etcd::cmd::ConfigError;
use s3lite_host_ports::host::HostPorts;
use s3lite_http::internal::rest;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ports::cmd::engine_vocab::{MARK_DELETE, NO_OP, SRBucketDeleteOp};
use s3lite_ports::hubs::iam::{CredentialLookup, IamSecretKeys};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::set;
use s3lite_types::cmd::{
    HTTPRangeSpecMethods, LARGE, RMetricName, RemoteTargetConnectionErr, ReplicationLatency, SMALL,
    TOTAL, endpoint,
};
use s3lite_types::domain::types::typed_errors::PeerError;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_INTERNAL_ERROR, ERR_SITE_REPLICATION_INVALID_REQUEST};
use s3lite_types::reloc::iam::SVC_USER;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, MIN_LARGE_OBJ_SIZE, RTimedMetrics, XferStats, new_xfer_stats,
};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use s3lite_xl_storage::cmd::rename;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use crate::s3_client;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock as PLRwLock;
use parking_lot::RwLock;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::versioning;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::logger;
use s3lite_rt::supervisor::spawn_supervised;

/// SRError - wrapped error for site replication.
#[derive(Clone, Debug)]
pub struct SRError {
    pub cause: Arc<anyhow::Error>,
    pub code: APIErrorCode,
}

impl std::fmt::Display for SRError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for SRError {}

impl SRError {
    pub fn error(&self) -> String {
        self.cause.to_string()
    }
}

/// What a log line of the bucket metadata replication tells about one configuration of a bucket.
pub struct ReplicationNote<'note> {
    pub bucket: &'note str,
    pub file: &'note str,
    pub reason: &'note str,
    /// The time stamp the event carries.
    pub source_time: Timestamp,
    /// The creation time of the bucket on this site.
    pub created: Timestamp,
    pub detail: &'note str,
}

// SRMetricsSummary captures summary of replication counts across buckets on site
// along with op metrics rollup.
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetricsSummary {
    // op metrics roll up
    #[serde(rename = "activeWorkers")]
    pub active_workers: ActiveWorkerStat,

    // Total Replica size in bytes
    #[serde(rename = "replicaSize")]
    pub replica_size: i64,

    // Total number of replica received
    #[serde(rename = "replicaCount")]
    pub replica_count: i64,
    // Queued operations
    #[serde(rename = "queued")]
    pub queued: InQueueMetric,
    // Proxy stats
    #[serde(rename = "proxied")]
    pub proxied: ProxyMetric,
    // replication metrics summary for each site replication peer
    #[serde(rename = "replMetrics")]
    pub metrics: HashMap<String, SRMetric>,
    // uptime of node being queried for site replication metrics
    #[serde(rename = "uptime")]
    pub uptime: i64,
}

// Access key of service account used for perform cluster-replication
// operations.
pub const SITE_REPLICATOR_SVC_ACC: &str = "site-replicator-0";

#[derive(Clone, Debug, Default)]
pub struct SrPeerInfo {
    pub peer_info: admin_types::PeerInfo,
    pub endpoint_url: Option<url::Url>,
}

impl std::ops::Deref for SrPeerInfo {
    type Target = admin_types::PeerInfo;
    fn deref(&self) -> &Self::Target {
        &self.peer_info
    }
}

/// How often the healing runs and how long a refresh may take before it is logged.
#[derive(Clone, Copy, Debug)]
pub struct HealSchedule {
    pub interval: Duration,
    pub slow_refresh: Duration,
}

impl Default for HealSchedule {
    fn default() -> Self {
        Self { interval: SITE_HEAL_TIME_INTERVAL, slow_refresh: Duration::from_secs(10) }
    }
}

pub type SrState = SrStateV1;

/// The contexts a site replication system reads besides its own state (IAM, config, bucket metadata, notification,
/// replication, infrastructure).
#[derive(Clone, Copy)]
pub struct SrDeps {
    pub iam: &'static IamState,
    pub cfg: HostPorts<'static>,
    pub buckets: &'static BucketsState,
    pub notify: &'static NotifyState,
    pub repl: &'static ReplState,
    pub infra: &'static InfraState,
    /// The whole state, for the helpers that read more contexts (net performance tests).
    pub app: &'static AppState,
}

impl SrDeps {
    pub fn of(app: &'static AppState) -> SrDeps {
        SrDeps { iam: &app.iam, cfg: app.host_ports(), buckets: &app.buckets, notify: &app.notify, repl: &app.repl, infra: &app.infra, app }
    }
}

// SRStats has replication stats at site level
// NOTE(port): not serde-derived (holds Arc<lock>); the shared fields are Arcs so a handle can be
// cloned into the trackEWMA task (Go: `go s.trackEWMA()` on the escaping &s).
#[derive(Clone)]
pub struct SRStats {
    // Total Replica size in bytes
    pub replica_size: Arc<AtomicI64>,
    // Total Replica received
    pub replica_count: Arc<AtomicI64>,
    pub status_by_deployment: Arc<PLRwLock<HashMap<String, SRStatus>>>, // json:"srStatusMap"

    pub moving_avg_ticker: Duration, // Ticker for calculating moving averages (time.NewTicker(2s))
    pub lock: Arc<PLRwLock<()>>,   // mutex for srStats
}

impl SRStats {
    pub fn update(&self, state: &ReplStat, deployment_id: &str) {
        let _write_guard = self.lock.write(); // defer sr.lock.Unlock()
        let mut statuses = self.status_by_deployment.write();
        let status = statuses.entry(deployment_id.to_string()).or_insert_with(|| SRStatus {
            xfer_rate_lrg: Some(new_xfer_stats()),
            xfer_rate_sml: Some(new_xfer_stats()),
            ..Default::default()
        });
        status.endpoint = state.endpoint.clone();
        status.secure = state.secure;
        if state.completed {
            status.replicated_size += state.transfer_size;
            status.replicated_count += 1;
            if state.transfer_duration > Duration::ZERO {
                status.latency.update(state.transfer_size, state.transfer_duration);
                status.update_xfer_rate(state.transfer_size, state.transfer_duration);
            }
        } else if state.failed {
            status.failed.addsize(state.transfer_size, state.err.as_ref());
        }
    }

    pub fn get(&self, replication: &ReplState) -> HashMap<String, SRMetric> {
        let endpoint_health = replication.bucket_target_sys.read().clone().unwrap().health_stats();

        let _read_guard = self.lock.read(); // defer sr.lock.RUnlock()
        let statuses = self.status_by_deployment.read();
        statuses.iter().map(|(deployment_id, status)| (deployment_id.clone(), status.to_metric(deployment_id, &endpoint_health))).collect()
    }
}

impl SRStats {
    pub async fn track_ewma(&self) {
        let mut ticker = tokio::time::interval(self.moving_avg_ticker);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    self.update_moving_avg();
                }
                _ = GLOBAL_CONTEXT.cancelled() => {
                    return;
                }
            }
        }
    }

    pub fn update_moving_avg(&self) {
        let _write_guard = self.lock.write(); // defer sr.lock.Unlock()
        for status in self.status_by_deployment.read().values() {
            status.xfer_rate_lrg.as_ref().unwrap().measure.as_ref().unwrap().update_exponential_moving_average(Timestamp::now());
            status.xfer_rate_sml.as_ref().unwrap().measure.as_ref().unwrap().update_exponential_moving_average(Timestamp::now());
        }
    }
}

#[derive(Default)]
pub struct SiteReplicatorCred {
    // secretKey + embedded sync.RWMutex
    pub secret_key: RwLock<String>,
}

impl SiteReplicatorCred {
    /// Get or attempt to load site replicator credentials from disk.
    pub async fn get_value(&self, iam: &IamState) -> Result<String> {
        let secret_key = self.secret_key.read().clone();

        if !secret_key.is_empty() {
            return Ok(secret_key);
        }

        let secret_key = iam.iam_sys.load_secret_key(&GLOBAL_CONTEXT, SITE_REPLICATOR_SVC_ACC, SVC_USER).await?;
        self.set(&secret_key);
        Ok(secret_key)
    }

    pub fn set(&self, secret_key: &str) {
        *self.secret_key.write() = secret_key.to_string();
    }

    pub fn is_valid(&self) -> bool {
        !(*self.secret_key.read()).is_empty()
    }
}

//msgp:ignore siteResyncMetrics
pub struct SiteResyncMetrics {
    pub rw_mutex: PLRwLock<SiteResyncMetricsState>,
    /// The replication context whose site replication system decides whether resync state is kept.
    pub repl: &'static ReplState,
    /// The infrastructure slots (the object layer the status is loaded from and saved to).
    pub infra: &'static InfraState,
}

impl SiteResyncMetrics {
    // init site resync metrics
    pub async fn init(&self, ctx: &Ctx) {
        // Run the site resync metrics load in a loop
        loop {
            if self.load(self.infra.object_layer()).await.is_ok() {
                ctx.cancelled().await;
                return;
            }
            let duration = std::cmp::max(Duration::from_secs_f64(rand::random::<f64>() * 10.0),
                // Make sure to sleep at least a second to avoid high CPU ticks.
                Duration::from_secs(1));
            tokio::time::sleep(duration).await;
        }
    }

    // load resync metrics saved on disk into memory
    pub async fn load(&self, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        let Some(obj_api) = obj_api else { return Err(anyhow::Error::new(PeerError::ServerNotInitialized)) };
        let info = self.repl.site_replication_sys.get_cluster_info().await?;
        if !info.enabled {
            return Ok(());
        }
        for peer in info.sites.iter().filter(|peer| peer.deployment_id != self.repl.site_replication_sys.deployment_id()) {
            let status = load_site_resync_metadata(&obj_api, &peer.deployment_id).await?;
            let mut state = self.rw_mutex.write();
            if !state.peer_resync_map.contains_key(&peer.deployment_id) {
                state.peer_resync_map.insert(peer.deployment_id.clone(), ResyncState { resync_id: status.resync_id.clone(), last_saved: Timestamp::default() });
                state.resync_status.insert(status.resync_id.clone(), status);
            }
        }
        Ok(())
    }

    pub fn report(&self, deployment_id: &str) -> Option<admin_types::SiteResyncMetrics> {
        let state = self.rw_mutex.read();
        let resync_state = state.peer_resync_map.get(deployment_id)?;
        let status = state.resync_status.get(&resync_state.resync_id)?;
        let mut metrics = admin_types::SiteResyncMetrics {
            collected_at: status.last_update,
            start_time: status.start_time,
            last_update: status.last_update,
            resync_status: status.status.string(),
            resync_id: resync_state.resync_id.clone(),
            depl_id: status.depl_id.clone(),
            replicated_size: status.replicated_size,
            replicated_count: status.replicated_count,
            failed_size: status.failed_size,
            failed_count: status.failed_count,
            bucket: status.bucket.clone(),
            object: status.object.clone(),
            num_buckets: status.tot_buckets as i64,
            ..Default::default()
        };
        metrics.failed_buckets.extend(status.bucket_statuses.iter().filter(|(_, bucket_status)| **bucket_status == RESYNC_FAILED).map(|(bucket, _)| bucket.clone()));
        Some(metrics)
    }

    // save in-memory stats to disk
    pub async fn save(&self, ctx: &Ctx) {
        let mut save_timer = Box::pin(tokio::time::sleep(SITE_RESYNC_SAVE_INTERVAL));
        loop {
            tokio::select! {
                _ = &mut save_timer => {
                    if self.repl.site_replication_sys.is_enabled() {
                        // NOTE(port): Go holds sm.Lock across wg.Wait(); a parking_lot guard cannot be
                        // held across .await, so the state is updated under the lock and the lock is
                        // released before waiting for the save tasks.
                        for handle in self.start_pending_saves() {
                            let _ = handle.await;
                        }
                    }
                    save_timer.as_mut().reset(tokio::time::Instant::now() + SITE_RESYNC_SAVE_INTERVAL);
                }
                _ = ctx.cancelled() => {
                    return;
                }
            }
        }
    }

    /// Starts saving the status of every peer whose status changed since it was saved last.
    pub fn start_pending_saves(&self) -> Vec<tokio::task::JoinHandle<()>> {
        let mut handles = Vec::new();
        let mut state = self.rw_mutex.write();
        let deployment_ids: Vec<String> = state.peer_resync_map.keys().cloned().collect();
        for deployment_id in deployment_ids {
            let mut resync_state = state.peer_resync_map.get(&deployment_id).unwrap().clone();
            let Some(status) = state.resync_status.get(&resync_state.resync_id).cloned() else { continue };
            if !(status.status.is_valid() && status.last_update > resync_state.last_saved) {
                continue;
            }
            resync_state.last_saved = utc_now();
            state.peer_resync_map.insert(deployment_id, resync_state);
            handles.push(tokio::spawn(save_status_to_disk(self.infra, status)));
        }
        handles
    }

    // update overall site resync state
    pub fn update_state(&self, status: &SiteResyncStatus) -> Result<()> {
        if !self.repl.site_replication_sys.is_enabled() {
            return Ok(());
        }
        let mut state = self.rw_mutex.write(); // defer sm.Unlock()
        match status.status {
            RESYNC_STARTED => {
                state.peer_resync_map.insert(status.depl_id.clone(), ResyncState { resync_id: status.resync_id.clone(), last_saved: Timestamp::default() });
                state.resync_status.insert(status.resync_id.clone(), status.clone());
                Ok(())
            }
            RESYNC_COMPLETED | RESYNC_CANCELED | RESYNC_FAILED => self.record_finished(&mut state, status),
            _ => Ok(()),
        }
    }

    /// Records a resync that ended: an already known status gets the end, an unknown one is added and saved.
    fn record_finished(&self, state: &mut SiteResyncMetricsState, status: &SiteResyncStatus) -> Result<()> {
        if let Some(known) = state.resync_status.get_mut(&status.resync_id) {
            known.last_update = status.last_update;
            known.status = status.status;
            if status.status == RESYNC_CANCELED {
                cancel_unfinished_buckets(known);
            }
            return Ok(());
        }
        state.resync_status.insert(status.resync_id.clone(), status.clone());
        // TODO(port): saveSiteResyncMetadata is async in Rust; blocking here to keep the Go call shape
        let Some(obj_api) = self.infra.object_layer() else {
            return Err(anyhow::Error::new(PeerError::ServerNotInitialized));
        };
        s3lite_rt::block_on(save_site_resync_metadata(status, &obj_api))
    }

    // increment SyncedBuckets count
    pub fn inc_bucket(&self, replication: &ReplState, options: &ResyncOpts, bucket_status: ResyncStatusType) {
        if !replication.site_replication_sys.is_enabled() {
            return;
        }
        let mut state = self.rw_mutex.write(); // defer sm.Unlock()
        let Some(status) = state.resync_status.get_mut(&options.resync_id) else { return };
        if status.bucket_statuses.get(&options.bucket) == Some(&RESYNC_CANCELED) {
            return;
        }
        match bucket_status {
            RESYNC_CANCELED => {
                status.bucket_statuses.insert(options.bucket.clone(), RESYNC_CANCELED);
                status.status = RESYNC_CANCELED;
                status.last_update = utc_now();
            }
            RESYNC_COMPLETED | RESYNC_FAILED => {
                status.bucket_statuses.insert(options.bucket.clone(), bucket_status);
                status.status = site_resync_status(status.status, &status.bucket_statuses);
                status.last_update = utc_now();
            }
            _ => {}
        }
    }

    // remove deleted bucket from active resync tracking
    pub fn delete_bucket(&self, replication: &ReplState, bucket: &str) {
        if !replication.site_replication_sys.is_enabled() {
            return;
        }
        let mut state = self.rw_mutex.write(); // defer sm.Unlock()
        let resync_ids: Vec<String> = state.peer_resync_map.values().map(|resync_state| resync_state.resync_id.clone()).collect();
        for resync_id in resync_ids {
            let Some(status) = state.resync_status.get_mut(&resync_id) else { return };
            if matches!(status.status, RESYNC_COMPLETED | RESYNC_FAILED) {
                return;
            }
            status.bucket_statuses.remove(bucket);
        }
    }
}

pub fn log_bucket_config_replication(ctx: &Ctx, note: ReplicationNote<'_>) {
    let ReplicationNote { bucket, file, reason, source_time, created, detail } = note;
    // LogOnceIf compares error text as well as its key. Keep both stable; changing
    // times and peer errors belong in ReqInfo, not in the error's message.
    let request = logger::ReqInfo { api: "SiteReplicationMetadata".to_string(), bucket_name: bucket.to_string().into(), ..Default::default() };
    request.append_tags("field", file);
    request.append_tags("sourceTime", &source_time.to_rfc3339_nano());
    request.append_tags("created", &created.to_rfc3339_nano());
    request.append_tags("detail", detail);
    repl_log_once_if(&logger::set_req_info(ctx, Arc::new(request)), Some(&anyhow!("{}", "bucket metadata replication: ".to_string() + reason)),
        &("bucket-metadata/".to_string() + bucket + "/" + file + "/" + reason), &[logger::WARNING_KIND]);
}

/// mergeExpiryWithLCConfig merges the given ILM expiry configuration with the
/// supplied current bucket lifecycle document and returns the merged XML. The
/// current document must be read by the caller while holding metadata.lock (see
/// BucketMetadataSys.UpdateExpiryLCConfig) so a concurrent lifecycle transition
/// change cannot be lost between the read and the merged save (issue #105).
pub fn merge_expiry_with_lc_config(_bucket: &str, metadata: &BucketMetadata, exp_lc_cfg: Option<&str>, updated_at: Timestamp) -> Result<Vec<u8>> {
    let mut current_rules: HashMap<String, lifecycle::Rule> = HashMap::new();
    let mut xml_name = Default::default();
    if !metadata.lifecycle_config_xml.is_empty() {
        let current_config = lifecycle::Lifecycle::unmarshal_xml_bytes(&metadata.lifecycle_config_xml)?;
        current_rules = rules_by_id(&current_config);
        xml_name = current_config.xml_name;
    }

    // get latest expiry rules
    let mut latest_rules: HashMap<String, lifecycle::Rule> = HashMap::new();
    if let Some(encoded) = exp_lc_cfg {
        let latest_data = base64::engine::general_purpose::STANDARD.decode(encoded)?;
        let latest_config = lifecycle::Lifecycle::unmarshal_xml_bytes(&latest_data)?;
        latest_rules = rules_by_id(&latest_config);
        xml_name = latest_config.xml_name;
    }

    // check if current expiry rules are there in new one. if not remove the expiration
    // part of rule as they may have been removed from latest updated one
    drop_stale_expiry(&mut current_rules, &latest_rules);
    // append now
    merge_latest_rules(&mut current_rules, &latest_rules);

    // no rules, return
    if current_rules.is_empty() {
        return Ok(Vec::new());
    }

    // get final list for write
    let final_config = lifecycle::Lifecycle { xml_name, rules: current_rules.into_values().collect(), expiry_updated_at: Some(updated_at), ..Default::default() };

    // Validate against the object-lock retention from the locked metadata
    // snapshot rather than re-reading it, which would risk a re-entrant
    // metadata load while metadata.lock is held (issue #105).
    let retention = metadata.object_lock_config.as_ref().map_or_else(objectlock::Retention::default, |config| config.to_retention());
    final_config.ensure_valid(&retention)?;
    final_config.marshal_xml_bytes()
}

/// enablePeerBucketVersioning turns versioning on for a bucket that is being
/// created or adopted. With lockEnabled, Object Lock requires every object to
/// be versioned: the S3 API rejects suspended or prefix-excluded versioning on
/// a locked bucket, so such a configuration is replaced rather than preserved.
pub fn enable_peer_bucket_versioning(metadata: &mut BucketMetadata, lock_enabled: bool) -> Result<()> {
    if metadata.versioning_config_xml.is_empty() {
        metadata.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
        if time_is_zero(&metadata.versioning_config_updated_at) {
            metadata.versioning_config_updated_at = metadata.created;
        }
        return Ok(());
    }
    let mut xml_reader: &[u8] = &metadata.versioning_config_xml[..];
    let parsed = versioning::parse_config(&mut xml_reader);
    let Ok(mut config) = parsed else {
        metadata.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
        metadata.versioning_config_updated_at = local_bucket_config_updated_at(metadata.clone(), BUCKET_VERSIONING_CONFIG, utc_now());
        return Ok(());
    };
    if lock_enabled && (config.suspended() || config.prefixes_excluded()) {
        metadata.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
        metadata.versioning_config_updated_at = local_bucket_config_updated_at(metadata.clone(), BUCKET_VERSIONING_CONFIG, utc_now());
        return Ok(());
    }
    if config.enabled() {
        return Ok(());
    }
    config.status = versioning::ENABLED.to_string();
    metadata.versioning_config_xml = xml_marshal(&config)?;
    metadata.versioning_config_updated_at = local_bucket_config_updated_at(metadata.clone(), BUCKET_VERSIONING_CONFIG, utc_now());
    Ok(())
}

pub fn get_sr_bucket_delete_op(is_site_replicated: bool) -> SRBucketDeleteOp {
    if !is_site_replicated {
        return NO_OP;
    }
    MARK_DELETE
}

pub fn new_sr_stats() -> SRStats {
    let stats = SRStats {
        replica_size: Arc::new(AtomicI64::new(0)),
        replica_count: Arc::new(AtomicI64::new(0)),
        status_by_deployment: Arc::new(PLRwLock::new(HashMap::new())),
        moving_avg_ticker: Duration::from_secs(2),
        lock: Arc::new(PLRwLock::new(())),
    };
    let tracked = stats.clone();
    spawn_supervised("site replication stats EWMA", GLOBAL_CONTEXT.to_token(), move || {
        let tracked = tracked.clone();
        async move { tracked.track_ewma().await }
    });
    stats
}

pub fn err_sr_invalid_request(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_INVALID_REQUEST,
    })
}

pub fn wrap_sr_err(err: impl Into<anyhow::Error>) -> SRError {
    SRError { cause: sr_cause(err), code: ERR_INTERNAL_ERROR }
}

// SRMetric captures replication metrics for a deployment
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetric {
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "totalDowntime")]
    pub total_downtime: Duration,
    #[serde(rename = "lastOnline")]
    pub last_online: Timestamp,
    #[serde(rename = "isOnline")]
    pub online: bool,
    #[serde(rename = "latency")]
    pub latency: admin_types::LatencyStat,

    // replication metrics across buckets roll up
    #[serde(rename = "replicatedSize")]
    pub replicated_size: i64,
    // Total number of completed operations
    #[serde(rename = "replicatedCount")]
    pub replicated_count: i64,
    // Failed captures replication errors in various time windows

    #[serde(rename = "failed")]
    pub failed: admin_types::TimedErrStats,

    #[serde(rename = "transferSummary")]
    pub xfer_stats: HashMap<RMetricName, XferStats>,
}

pub const SITE_HEAL_TIME_INTERVAL: Duration = Duration::from_secs(30);

/// srStateV1 represents version 1 of the site replication state persistence
/// format.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "srStateV1")]
pub struct SrStateV1 {
    #[serde(rename = "name")]
    pub name: String,

    // Peers maps peers by their deploymentID
    #[serde(rename = "peers", default)]
    pub peers: HashMap<String, admin_types::PeerInfo>,
    #[serde(rename = "serviceAccountAccessKey", default)]
    pub service_account_access_key: String,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: Timestamp,
}

// SRStatus has replication stats at deployment level
#[derive(Default, Serialize, Deserialize)]
pub struct SRStatus {
    #[serde(rename = "completedReplicationSize")]
    pub replicated_size: i64,
    // Total number of failed operations including metadata updates in the last minute
    #[serde(rename = "failedReplication")]
    pub failed: RTimedMetrics,
    // Total number of completed operations
    #[serde(rename = "replicationCount")]
    pub replicated_count: i64,
    // Replication latency information
    #[serde(rename = "replicationLatency")]
    pub latency: ReplicationLatency,
    // transfer rate for large uploads
    #[serde(rename = "largeTransferRate", alias = "lt")]
    pub xfer_rate_lrg: Option<XferStats>,
    // transfer rate for small uploads
    #[serde(rename = "smallTransferRate", alias = "st")]
    pub xfer_rate_sml: Option<XferStats>,
    // Endpoint is the replication target endpoint
    #[serde(skip)]
    pub endpoint: String,
    // Secure is true if the replication target endpoint is secure
    #[serde(skip)]
    pub secure: bool,
}

impl SRStatus {
    pub fn update_xfer_rate(&mut self, size: i64, duration: Duration) {
        let rate = if size > MIN_LARGE_OBJ_SIZE { &mut self.xfer_rate_lrg } else { &mut self.xfer_rate_sml };
        rate.as_mut().unwrap().add_size(size, duration);
    }

    /// The transfer rates of the large and small uploads and their total, by metric name.
    pub fn transfer_summary(&self) -> HashMap<RMetricName, XferStats> {
        let mut total = new_xfer_stats();
        let mut summary: HashMap<RMetricName, XferStats> = HashMap::new();
        for (name, rate) in [(LARGE, &self.xfer_rate_lrg), (SMALL, &self.xfer_rate_sml)] {
            if let Some(rate) = rate {
                summary.insert(name.to_string(), rate.duplicate());
                total = total.merge(rate);
            }
        }
        summary.insert(TOTAL.to_string(), total);
        summary
    }

    /// The metric of the replication target of `deployment_id`, with what is known about the health of its endpoint.
    pub fn to_metric(&self, deployment_id: &str, endpoint_health: &HashMap<String, EpHealth>) -> SRMetric {
        let mut metric = SRMetric {
            replicated_size: self.replicated_size,
            replicated_count: self.replicated_count,
            deployment_id: deployment_id.to_string(),
            failed: self.failed.to_metric(),
            xfer_stats: self.transfer_summary(),
            ..Default::default()
        };
        if let Some(health) = endpoint_health.get(&self.endpoint) {
            metric.endpoint = health.endpoint.clone();
            metric.total_downtime = health.offline_duration;
            metric.last_online = health.last_online;
            metric.online = health.online;
            metric.latency = admin_types::LatencyStat { curr: health.latency.curr, avg: health.latency.avg, max: health.latency.peak };
        }
        metric
    }
}

// guarded by siteResyncMetrics.RWMutex
#[derive(Default)]
pub struct SiteResyncMetricsState {
    // resyncStatus maps resync ID to resync status for peer
    pub resync_status: HashMap<String, SiteResyncStatus>,
    // map peer deployment ID to resync ID
    pub peer_resync_map: HashMap<String, ResyncState>,
}

#[derive(Debug, Clone, Default)]
pub struct ResyncState {
    pub resync_id: String,
    pub last_saved: Timestamp,
}

pub const SITE_RESYNC_SAVE_INTERVAL: Duration = Duration::from_secs(10);

// SiteResyncStatus captures current replication resync status for a target site
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SiteResyncStatus {
    #[serde(rename = "version", alias = "v")]
    pub version: i32,
    // Overall site status
    #[serde(rename = "st", alias = "ss")]
    pub status: ResyncStatusType,
    #[serde(rename = "dId", alias = "did")]
    pub depl_id: String,
    #[serde(rename = "buckets", alias = "bkts")]
    pub bucket_statuses: HashMap<String, ResyncStatusType>,
    #[serde(rename = "totbuckets", alias = "tb")]
    pub tot_buckets: i32,
    // embedded `TargetReplicationResyncStatus` (json:"currSt" msg:"cst")
    #[serde(rename = "currSt", alias = "cst")]
    pub target_replication_resync_status: TargetReplicationResyncStatus,
}

// embedded struct promotion
impl std::ops::Deref for SiteResyncStatus {
    type Target = TargetReplicationResyncStatus;
    fn deref(&self) -> &TargetReplicationResyncStatus {
        &self.target_replication_resync_status
    }
}

impl std::ops::DerefMut for SiteResyncStatus {
    fn deref_mut(&mut self) -> &mut TargetReplicationResyncStatus {
        &mut self.target_replication_resync_status
    }
}

impl SiteResyncStatus {
    // (s == nil is not representable)
    pub fn clone(&self) -> SiteResyncStatus {
        let source = self;
        let mut copy = SiteResyncStatus {
            version: source.version,
            status: source.status,
            depl_id: source.depl_id.clone(),
            bucket_statuses: HashMap::new(),
            tot_buckets: source.tot_buckets,
            target_replication_resync_status: source.target_replication_resync_status.clone(),
        };
        copy.bucket_statuses = HashMap::with_capacity(source.bucket_statuses.len());
        copy.bucket_statuses.extend(source.bucket_statuses.iter().map(|(k, bucket_status)| (k.clone(), *bucket_status)));
        copy
    }
}

/// load site resync metadata from disk
pub async fn load_site_resync_metadata(obj_api: &Arc<dyn ObjectLayer>, deployment_id: &str) -> Result<SiteResyncStatus> {
    let mut status = SiteResyncStatus::default();
    let data = read_config(&GLOBAL_CONTEXT, obj_api, &get_sr_resync_file_path(deployment_id)).await?;
    if data.is_empty() {
        // Seems to be empty.
        return Ok(status);
    }
    if data.len() <= 4 {
        return Err(anyhow!("site resync: no data"));
    }
    // Read resync meta header
    let format = u16::from_le_bytes([data[0], data[1]]);
    if format != SITE_RESYNC_META_FORMAT {
        return Err(anyhow!("resyncMeta: unknown format: {format}"));
    }
    let version = u16::from_le_bytes([data[2], data[3]]);
    if version != SITE_RESYNC_META_VERSION {
        return Err(anyhow!("resyncMeta: unknown version: {version}"));
    }
    // OK, parse data.
    status.unmarshal_msg(&data[4..])?;

    if status.version as u16 != SITE_RESYNC_META_VERSION_V1 {
        return Err(anyhow!("unexpected resync meta version: {}", status.version));
    }
    Ok(status)
}

/// Saves the status to the object layer when it is up.
async fn save_status_to_disk(infra: &'static InfraState, status: SiteResyncStatus) {
    if let Some(obj_api) = infra.object_layer() {
        let _ = save_site_resync_metadata(&status, &obj_api).await;
    }
}

/// Marks the buckets of a canceled resync that did not finish as canceled.
fn cancel_unfinished_buckets(status: &mut SiteResyncStatus) {
    for bucket_status in status.bucket_statuses.values_mut() {
        if *bucket_status == RESYNC_PENDING || *bucket_status == RESYNC_STARTED {
            *bucket_status = RESYNC_CANCELED;
        }
    }
}

/// save resync status of peer to resync/depl-id.meta
pub async fn save_site_resync_metadata(status: &SiteResyncStatus, object_api: &Arc<dyn ObjectLayer>) -> Result<()> {
    // (objectAPI == nil check: not applicable, objectAPI is a non-null reference)
    let mut data: Vec<u8> = vec![0u8; 4];

    // Initialize the resync meta header.
    data[0..2].copy_from_slice(&SITE_RESYNC_META_FORMAT.to_le_bytes());
    data[2..4].copy_from_slice(&SITE_RESYNC_META_VERSION.to_le_bytes());

    data = status.marshal_msg(data)?;
    save_config(&GLOBAL_CONTEXT, object_api, &get_sr_resync_file_path(&status.depl_id), &data).await
}

// returns overall resync status from individual bucket resync status map
pub fn site_resync_status(current_status: ResyncStatusType, bucket_statuses: &HashMap<String, ResyncStatusType>) -> ResyncStatusType {
    // avoid overwriting canceled resync status
    if current_status != RESYNC_STARTED {
        return current_status;
    }
    let total_buckets = bucket_statuses.len();
    let completed_count = bucket_statuses.values().filter(|status| **status == RESYNC_COMPLETED).count();
    let failed_count = bucket_statuses.values().filter(|status| **status == RESYNC_FAILED).count();
    if completed_count == total_buckets {
        return RESYNC_COMPLETED;
    }
    if completed_count + failed_count == total_buckets {
        return RESYNC_FAILED;
    }
    RESYNC_STARTED
}

/// The rules of a lifecycle configuration by their ids.
pub fn rules_by_id(config: &lifecycle::Lifecycle) -> HashMap<String, lifecycle::Rule> {
    config.rules.iter().map(|rule| (rule.id.clone(), rule.clone())).collect()
}

/// Removes the expiration of the current rules that are not in the latest expiry rules: they may have been removed from
/// the latest updated configuration.
fn drop_stale_expiry(current_rules: &mut HashMap<String, lifecycle::Rule>, latest_rules: &HashMap<String, lifecycle::Rule>) {
    let ids: Vec<String> = current_rules.keys().cloned().collect();
    for id in ids {
        let mut rule = current_rules[&id].clone();
        let has_expiry = !rule.expiration.is_null() || !rule.noncurrent_version_expiration.is_null();
        if !has_expiry || latest_rules.contains_key(&id) {
            continue;
        }
        // if rule getting removed was pure expiry rule (may be got to this site
        // as part of replication of expiry rules), remove it. Otherwise remove
        // only the expiry part of it
        if rule.transition.is_null() && rule.noncurrent_version_transition.is_null() {
            current_rules.remove(&id);
        } else {
            rule.expiration = lifecycle::Expiration::default();
            rule.noncurrent_version_expiration = lifecycle::NoncurrentVersionExpiration::default();
            current_rules.insert(id, rule);
        }
    }
}

/// Adds the latest expiry rules. A rule that is already in the current rules gets the latest non transition details and
/// keeps its transitions; this may happen if ILM expiry replication was disabled for sometime and rules were updated
/// independently in different sites.
fn merge_latest_rules(current_rules: &mut HashMap<String, lifecycle::Rule>, latest_rules: &HashMap<String, lifecycle::Rule>) {
    for (id, rule) in latest_rules.iter() {
        let merged = match current_rules.get(id) {
            Some(existing) => {
                let mut merged = rule.clone_non_transition();
                merged.transition = existing.transition.clone();
                merged.noncurrent_version_transition = existing.noncurrent_version_transition.clone();
                merged
            }
            None => rule.clone(),
        };
        current_rules.insert(id.clone(), merged);
    }
}

pub fn sr_cause(error: impl Into<anyhow::Error>) -> Arc<anyhow::Error> {
    Arc::new(error.into())
}

pub const SITE_RESYNC_META_FORMAT: u16 = 1;

pub const SITE_RESYNC_META_VERSION_V1: u16 = 1;

pub const SITE_RESYNC_META_VERSION: u16 = SITE_RESYNC_META_VERSION_V1;

pub fn get_sr_resync_file_path(deployment_id: &str) -> String {
    path_join(&[SITE_RESYNC_PREFIX, &format!("{deployment_id}.meta")])
}

pub fn time_is_zero(timestamp: &Timestamp) -> bool {
    timestamp.is_zero()
}

// ---- more local helpers for Go stdlib bits (errors.Unwrap, encoding/xml, time.IsZero, net/url Host) ----
pub fn xml_marshal<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    Ok(quick_xml::se::to_string(value)?.into_bytes())
}

impl SRMetricsSummary {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "ActiveWorkers");
        output = self.active_workers.encode_msg(output);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size as i64);
        output = msgp::append_string(output, "ReplicaCount");
        output = msgp::append_int64(output, self.replica_count as i64);
        output = msgp::append_string(output, "Queued");
        output = self.queued.encode_msg(output);
        output = msgp::append_string(output, "Proxied");
        output = self.proxied.encode_msg(output);
        output = msgp::append_string(output, "Metrics");
        output = msgp::append_map_of(output, self.metrics.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| value.marshal_msg(output))?;
        output = msgp::append_string(output, "Uptime");
        output = msgp::append_int64(output, self.uptime as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SR_METRICS_SUMMARY_FIELDS)
    }

    fn decode_field_active_workers<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.active_workers.unmarshal_msg(bytes), &["ActiveWorkers"])
    }

    fn decode_field_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_size, msgp::read_int64_bytes), &["ReplicaSize"])
    }

    fn decode_field_replica_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_count, msgp::read_int64_bytes), &["ReplicaCount"])
    }

    fn decode_field_queued<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.queued.unmarshal_msg(bytes), &["Queued"])
    }

    fn decode_field_proxied<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.proxied.unmarshal_msg(bytes), &["Proxied"])
    }

    fn decode_field_metrics<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.metrics, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["Metrics"])
    }

    fn decode_field_uptime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.uptime, msgp::read_int64_bytes), &["Uptime"])
    }
}

// PORTED(msgp): SRStats (Go: map of 3; M is map[string]*SRStatus: a nil entry is dropped on decode). The Rust
// struct keeps the shared fields behind Arc handles, so both directions go through them; the unexported
// ticker and lock are not part of the wire form.
impl SRStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size.load(std::sync::atomic::Ordering::SeqCst));
        output = msgp::append_string(output, "ReplicaCount");
        output = msgp::append_int64(output, self.replica_count.load(std::sync::atomic::Ordering::SeqCst));
        output = msgp::append_string(output, "M");
        let statuses = self.status_by_deployment.read();
        msgp::append_map_of(output, statuses.iter(), |output, deployment| Ok(msgp::append_string(output, deployment)), |output, status| status.marshal_msg(output))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler: a field the message does not carry keeps its value.
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut wire = SrStatsOnWire::default();
        let rest = msgp::read_map_fields(&mut wire, bytes, SR_STATS_FIELDS)?;
        if let Some(size) = wire.replica_size {
            self.replica_size.store(size, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(count) = wire.replica_count {
            self.replica_count.store(count, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(statuses) = wire.statuses {
            *self.status_by_deployment.write() = statuses;
        }
        Ok(rest)
    }
}

impl SRMetric {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 9);
        output = msgp::append_string(output, "DeploymentID");
        output = msgp::append_string(output, &self.deployment_id);
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "TotalDowntime");
        output = msgp::append_duration(output, self.total_downtime.as_nanos() as i64);
        output = msgp::append_string(output, "LastOnline");
        output = msgp::append_go_time(output, self.last_online.clone());
        output = msgp::append_string(output, "Online");
        output = msgp::append_bool(output, self.online);
        output = msgp::append_string(output, "Latency");
        output = self.latency.encode_msg(output);
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Failed");
        output = self.failed.encode_msg(output);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SR_METRIC_FIELDS)
    }

    fn decode_field_deployment_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.deployment_id, msgp::read_string_bytes), &["DeploymentID"])
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_total_downtime<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_downtime, msgp::read_duration_bytes), &["TotalDowntime"])
    }

    fn decode_field_last_online<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_online, msgp::read_go_time_bytes), &["LastOnline"])
    }

    fn decode_field_online<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.online, msgp::read_bool_bytes), &["Online"])
    }

    fn decode_field_latency<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.latency.unmarshal_msg(bytes), &["Latency"])
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }
}

impl SRStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 8);
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "Failed");
        output = self.failed.encode_msg(output);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Latency");
        output = self.latency.encode_msg(output);
        output = msgp::append_string(output, "lt");
        output = msgp::append_option_with(output, self.xfer_rate_lrg.as_ref(), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "st");
        output = msgp::append_option_with(output, self.xfer_rate_sml.as_ref(), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "Secure");
        output = msgp::append_bool(output, self.secure);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SR_STATUS_FIELDS)
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_latency<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.latency.unmarshal_msg(bytes), &["Latency"])
    }

    fn decode_field_xfer_rate_lrg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.xfer_rate_lrg, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateLrg"])
    }

    fn decode_field_xfer_rate_sml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.xfer_rate_sml, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateSml"])
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_secure<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.secure, msgp::read_bool_bytes), &["Secure"])
    }
}

impl SiteResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        output = msgp::append_string(output, "ss");
        output = self.status.marshal_msg(output)?;
        output = msgp::append_string(output, "did");
        output = msgp::append_string(output, &self.depl_id);
        output = msgp::append_string(output, "bkts");
        output = msgp::append_map_of(output, self.bucket_statuses.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| value.marshal_msg(output))?;
        output = msgp::append_string(output, "tb");
        output = msgp::append_int(output, self.tot_buckets as i64);
        output = msgp::append_string(output, "cst");
        output = self.target_replication_resync_status.marshal_msg(output)?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SITE_RESYNC_STATUS_FIELDS)
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }

    fn decode_field_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.status.unmarshal_msg(bytes), &["Status"])
    }

    fn decode_field_depl_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depl_id, msgp::read_string_bytes), &["DeplID"])
    }

    fn decode_field_bucket_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.bucket_statuses, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["BucketStatuses"])
    }

    fn decode_field_tot_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.tot_buckets, msgp::read_int_bytes), &["TotBuckets"])
    }

    fn decode_field_target_replication_resync_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.target_replication_resync_status.unmarshal_msg(bytes), &["TargetReplicationResyncStatus"])
    }
}

impl SrState {
    pub fn get_site_client(&self, deps: SrDeps, deployment_id: &str) -> Result<SiteClient> {
        let creds = self.get_peer_creds(deps.iam)?;

        let Some(peer) = self.peers.get(deployment_id) else { return Err(ERR_SR_PEER_NOT_FOUND.clone().into()) };

        get_site_client(deps, &peer.endpoint, &creds.access_key, &creds.secret_key)
    }

    pub fn get_site_client_with_endpoint(&self, deps: SrDeps, deployment_id: &str, endpoint: &str) -> Result<SiteClient> {
        let creds = self.get_peer_creds(deps.iam)?;

        if !self.peers.contains_key(deployment_id) {
            return Err(ERR_SR_PEER_NOT_FOUND.clone().into());
        }
        get_site_client(deps, endpoint, &creds.access_key, &creds.secret_key)
    }

    pub fn get_peer_creds(&self, iam: &IamState) -> Result<auth::Credentials> {
        let (identity, ok) = iam.iam_sys.identity_record(&self.service_account_access_key)?;
        if !ok {
            return Err(anyhow!("site replication service account not found"));
        }
        Ok(identity.credentials)
    }
}

impl SrState {
    pub fn to_error_from_err_map(&self, err_map: &HashMap<String, Result<()>>, action_name: &str) -> Result<()> {
        if err_map.is_empty() {
            return Ok(());
        }

        // Get ordered list of keys of errMap
        let mut keys: Vec<String> = err_map.keys().cloned().collect();
        keys.sort();

        let mut success = 0;
        let mut msgs: Vec<String> = Vec::new();
        for deployment_id in keys.iter() {
            let name = self.peers.get(deployment_id).map_or_default(|peer| peer.name.clone());
            match &err_map[deployment_id] {
                Ok(()) => {
                    msgs.push(format!("'{action_name}' on site {name} ({deployment_id}): succeeded"));
                    success += 1;
                }
                Err(error) => {
                    msgs.push(format!("'{action_name}' on site {name} ({deployment_id}): failed({error})"));
                }
            }
        }
        if success == keys.len() {
            return Ok(());
        }
        Err(anyhow!("Site replication error(s): \n{}", msgs.join("\n")))
    }

    /// concDo calls actions concurrently. selfActionFn is run for the current
    /// cluster and peerActionFn is run for each peer replication cluster. The state
    /// must be a snapshot or remain protected by the caller throughout the call.
    pub async fn conc_do(&self, replication: &ReplState, self_action_fn: Option<SelfActionFn<'_>>, peer_action_fn: PeerActionFn<'_>, action_name: &str) -> Result<()> {
        let deployment_ids: Vec<String> = self.peers.keys().cloned().collect();
        let self_id = replication.site_replication_sys.deployment_id();
        let actions = deployment_ids.iter().map(|deployment_id| self.run_action(deployment_id, &self_id, &self_action_fn, &peer_action_fn));
        let results: Vec<Result<()>> = futures::future::join_all(actions).await;
        let mut err_map: HashMap<String, Result<()>> = HashMap::with_capacity(self.peers.len());
        for (deployment_id, result) in deployment_ids.into_iter().zip(results) {
            if let Err(error) = &result {
                self.mark_peer_offline_when_unreachable(replication, &deployment_id, error);
            }
            err_map.insert(deployment_id, result);
        }
        self.to_error_from_err_map(&err_map, action_name)
    }

    /// Runs the action of this site when `deployment_id` is `self_id`, else the action of the peer.
    async fn run_action(&self, deployment_id: &str, self_id: &str, self_action_fn: &Option<SelfActionFn<'_>>, peer_action_fn: &PeerActionFn<'_>) -> Result<()> {
        if deployment_id != self_id {
            return peer_action_fn(deployment_id.to_string(), self.peers[deployment_id].clone()).await;
        }
        match self_action_fn {
            Some(action) => action().await,
            None => Ok(()),
        }
    }

    /// Marks the bucket target of a peer offline when the error says the peer cannot be reached.
    fn mark_peer_offline_when_unreachable(&self, replication: &ReplState, deployment_id: &str, error: &anyhow::Error) {
        if !s3_client::is_network_or_host_down(error, true) {
            return;
        }
        let Ok(endpoint) = url::Url::parse(&self.peers[deployment_id].endpoint) else {
            return;
        };
        if !replication.bucket_target_sys.is_offline(&endpoint) {
            replication.bucket_target_sys.mark_offline(&endpoint);
        }
    }

    pub fn annotate_err(&self, annotation: &str, error: Result<()>) -> Result<()> {
        match error {
            Ok(()) => Ok(()),
            Err(error) => Err(anyhow!("{}: {}: {}", self.name, annotation, error)),
        }
    }

    pub fn annotate_peer_err(&self, dst_peer: &str, annotation: &str, error: Result<()>) -> Result<()> {
        match error {
            Ok(()) => Ok(()),
            Err(error) => Err(anyhow!("{}->{}: {}: {}", self.name, dst_peer, annotation, error)),
        }
    }

    /// Logs a failure of an action on a peer, annotated with the name of this site, the peer and the action.
    pub fn log_peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error) {
        if let Err(annotated) = self.annotate_peer_err(dst_peer, annotation, Err(failure)) {
            repl_log_if(&GLOBAL_CONTEXT, annotated, &[]);
        }
    }
}

impl SiteResyncMetrics {
    // update resync metrics per object
    pub fn update_metric(&self, replication: &ReplState, target_status: &TargetReplicationResyncStatus, resync_id: &str) {
        if !replication.site_replication_sys.is_enabled() {
            return;
        }
        let mut state = self.rw_mutex.write(); // defer sm.Unlock()
        let status = state.resync_status.entry(resync_id.to_string()).or_default();
        if target_status.replicated_count > 0 {
            status.replicated_count += 1;
            status.replicated_size += target_status.replicated_size;
        } else {
            status.failed_count += 1;
            status.failed_size += target_status.failed_size;
        }
        status.bucket = target_status.bucket.clone();
        status.object = target_status.object.clone();
        status.last_update = utc_now();
    }

    // Status returns current in-memory resync status for this deployment
    pub fn status(&self, deployment_id: &str) -> Result<SiteResyncStatus> {
        let state = self.rw_mutex.read(); // defer sm.RUnlock()
        state
            .peer_resync_map
            .get(deployment_id)
            .and_then(|resync_state| state.resync_status.get(&resync_state.resync_id))
            .cloned()
            .ok_or_else(|| ERR_SR_NO_RESYNC.clone().into())
    }

    // Status returns latest resync status for this deployment
    pub async fn site_status(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, deployment_id: &str) -> Result<SiteResyncStatus> {
        if !replication.site_replication_sys.is_enabled() {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        // check in-memory status
        if let Ok(status) = self.status(deployment_id) {
            return Ok(status);
        }
        // check disk resync status
        match load_site_resync_metadata(obj_api, deployment_id).await {
            Err(error) if error.to_string() == ConfigError::NotFound.to_string() => Ok(SiteResyncStatus::default()),
            loaded => loaded,
        }
    }
}

pub const SITE_RESYNC_PREFIX: &str = const_format::concatcp!(BUCKET_META_PREFIX, "/site-replication/resync");

const SR_METRICS_SUMMARY_FIELDS: &[msgp::FieldDecoder<SRMetricsSummary>] = &[
    msgp::FieldDecoder { name: "ActiveWorkers", bit: 0, decode: SRMetricsSummary::decode_field_active_workers },
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: SRMetricsSummary::decode_field_replica_size },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: SRMetricsSummary::decode_field_replica_count },
    msgp::FieldDecoder { name: "Queued", bit: 0, decode: SRMetricsSummary::decode_field_queued },
    msgp::FieldDecoder { name: "Proxied", bit: 0, decode: SRMetricsSummary::decode_field_proxied },
    msgp::FieldDecoder { name: "Metrics", bit: 0, decode: SRMetricsSummary::decode_field_metrics },
    msgp::FieldDecoder { name: "Uptime", bit: 0, decode: SRMetricsSummary::decode_field_uptime },
];

const SR_STATS_FIELDS: &[msgp::FieldDecoder<SrStatsOnWire>] = &[
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: SrStatsOnWire::decode_replica_size },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: SrStatsOnWire::decode_replica_count },
    msgp::FieldDecoder { name: "M", bit: 0, decode: SrStatsOnWire::decode_statuses },
];

const SR_METRIC_FIELDS: &[msgp::FieldDecoder<SRMetric>] = &[
    msgp::FieldDecoder { name: "DeploymentID", bit: 0, decode: SRMetric::decode_field_deployment_id },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: SRMetric::decode_field_endpoint },
    msgp::FieldDecoder { name: "TotalDowntime", bit: 0, decode: SRMetric::decode_field_total_downtime },
    msgp::FieldDecoder { name: "LastOnline", bit: 0, decode: SRMetric::decode_field_last_online },
    msgp::FieldDecoder { name: "Online", bit: 0, decode: SRMetric::decode_field_online },
    msgp::FieldDecoder { name: "Latency", bit: 0, decode: SRMetric::decode_field_latency },
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: SRMetric::decode_field_replicated_size },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: SRMetric::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: SRMetric::decode_field_failed },
];

const SR_STATUS_FIELDS: &[msgp::FieldDecoder<SRStatus>] = &[
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: SRStatus::decode_field_replicated_size },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: SRStatus::decode_field_failed },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: SRStatus::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Latency", bit: 0, decode: SRStatus::decode_field_latency },
    msgp::FieldDecoder { name: "lt", bit: 0, decode: SRStatus::decode_field_xfer_rate_lrg },
    msgp::FieldDecoder { name: "st", bit: 0, decode: SRStatus::decode_field_xfer_rate_sml },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: SRStatus::decode_field_endpoint },
    msgp::FieldDecoder { name: "Secure", bit: 0, decode: SRStatus::decode_field_secure },
];

const SITE_RESYNC_STATUS_FIELDS: &[msgp::FieldDecoder<SiteResyncStatus>] = &[
    msgp::FieldDecoder { name: "v", bit: 0, decode: SiteResyncStatus::decode_field_version },
    msgp::FieldDecoder { name: "ss", bit: 0, decode: SiteResyncStatus::decode_field_status },
    msgp::FieldDecoder { name: "did", bit: 0, decode: SiteResyncStatus::decode_field_depl_id },
    msgp::FieldDecoder { name: "bkts", bit: 0, decode: SiteResyncStatus::decode_field_bucket_statuses },
    msgp::FieldDecoder { name: "tb", bit: 0, decode: SiteResyncStatus::decode_field_tot_buckets },
    msgp::FieldDecoder { name: "cst", bit: 0, decode: SiteResyncStatus::decode_field_target_replication_resync_status },
];

pub static ERR_SR_PEER_NOT_FOUND: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("peer not found")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub type SelfActionFn<'a> = Box<dyn Fn() -> BoxFuture<'a, Result<()>> + Send + Sync + 'a>;

pub type PeerActionFn<'a> = Box<dyn Fn(String, admin_types::PeerInfo) -> BoxFuture<'a, Result<()>> + Send + Sync + 'a>;

pub static ERR_SR_NO_RESYNC: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("no resync in progress")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_NOT_ENABLED: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("site replication is not enabled")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

/// The message of the statistics: every field is present only when the message carries it.
#[derive(Default)]
struct SrStatsOnWire {
    replica_size: Option<i64>,
    replica_count: Option<i64>,
    statuses: Option<HashMap<String, SRStatus>>,
}

impl SrStatsOnWire {
    fn decode_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_some_into(bytes, &mut self.replica_size, |bytes, size| msgp::read_value_into(bytes, size, msgp::read_int64_bytes)), &["ReplicaSize"])
    }

    fn decode_replica_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_some_into(bytes, &mut self.replica_count, |bytes, count| msgp::read_value_into(bytes, count, msgp::read_int64_bytes)), &["ReplicaCount"])
    }

    fn decode_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let read_statuses = msgp::read_some_into(bytes, &mut self.statuses, |bytes, statuses| {
            msgp::read_present_map_into(
                bytes,
                statuses,
                |bytes, deployment| msgp::read_value_into(bytes, deployment, msgp::read_string_bytes),
                |bytes, status| status.unmarshal_msg(bytes),
            )
        });
        msgp::wrap(read_statuses, &["M"])
    }
}

pub fn get_site_client(deps: SrDeps, endpoint: &str, access_key: &str, secret_key: &str) -> Result<SiteClient> {
    let ep_url = url::Url::parse(endpoint)?;
    if deps.repl.bucket_target_sys.is_offline(&ep_url) {
        return Err(RemoteTargetConnectionErr {
            endpoint: ep_url.to_string(),
            err: Some(anyhow!("remote target is offline for endpoint {ep_url}").into()), ..Default::default()
        }
        .into());
    }
    SiteClient::dial(deps, ep_url.scheme(), &site_url_host(&ep_url), access_key, secret_key)
}

pub fn site_url_host(endpoint: &url::Url) -> String {
    let host = endpoint.host_str().unwrap_or("");
    endpoint.port().map_or_else(|| host.to_string(), |port| format!("{host}:{port}"))
}

pub fn new_site_resync_metrics(replication: &'static ReplState, infra: &'static InfraState, ctx: &Ctx) -> Arc<SiteResyncMetrics> {
    let metrics = Arc::new(SiteResyncMetrics {
        repl: replication,
        infra,
        rw_mutex: PLRwLock::new(SiteResyncMetricsState {
            resync_status: HashMap::new(),
            peer_resync_map: HashMap::new(),
        }),
    });
    let (saver, saver_ctx) = (metrics.clone(), ctx.clone());
    tokio::spawn(async move { saver.save(&saver_ctx).await });
    let (loader, loader_ctx) = (metrics.clone(), ctx.clone());
    tokio::spawn(async move { loader.init(&loader_ctx).await });
    metrics
}
