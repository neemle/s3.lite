//! The vocabulary of bucket replication that the rest of the core names (target client and health values, resync status
//! values, replication statistics values, the worker pool options, the replication config lookup, the multipart upload
//! helpers of the batch replicate job) without depending on the replication service, which is the crate
//! `s3lite-replication`.
#![warn(unused_must_use)]
#![allow(unused_imports, reason = "a pull-back target: it keeps the broad name environment of the stems its items were cut from")]
use super::*;
use crate::prelude::*;
use crate::admin_types;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use crate::s3_client;
use crate::s3_client as s3c;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock as PLRwLock;
use parking_lot::RwLock;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::versioning;
use crate::internal::bucket::replication;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::logger;
use crate::internal::crypto;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::kms;
use crate::internal::amztime;
use crate::internal::config::storageclass;
use crate::s3_client::pkg::encrypt;
use crate::s3_client::pkg::tags;
use chrono::{DateTime, Utc};
pub use crate::admin_types::ProxyMetric;

#[derive(Debug, Clone, Default)]
pub struct ReplicationPoolOpts {
    pub priority: String,
    pub max_workers: i32,
    pub max_l_workers: i32,
}

/// LargeWorkerCount is default number of workers assigned to large uploads ( >= 128MiB)
pub const LARGE_WORKER_COUNT: usize = 10;

/// WorkerMaxLimit max number of workers per node for "fast" mode
pub const WORKER_MAX_LIMIT: usize = 500;

/// TargetClient is the struct for remote target client.
pub struct TargetClient {
    pub client: s3_client::Client,
    pub health_check_duration: Duration,
    pub bucket: String, // remote bucket target
    pub replicate_sync: bool,
    pub storage_class: String, // storage class on remote
    pub disable_proxy: bool,
    pub arn: String, // ARN to uniquely identify remote target
    pub reset_id: String,
    pub endpoint: String,
    pub secure: bool,
}

// embedded *s3c.Client
impl std::ops::Deref for TargetClient {
    type Target = s3_client::Client;
    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

/// epHealth struct represents health of a replication target endpoint.
#[derive(Clone, Default)]
pub struct EpHealth {
    pub endpoint: String,
    pub scheme: String,
    pub online: bool,
    pub last_online: Timestamp,
    pub last_hc_at: Timestamp,
    pub offline_duration: Duration,
    pub latency: LatencyStat,
}

#[derive(Clone, Default)]
pub struct LatencyStat {
    pub lastmin: LastMinuteLatency,
    pub curr: Duration,
    pub avg: Duration,
    pub peak: Duration,
    pub n: i64,
}

impl LatencyStat {
    pub fn update(&mut self, sample: Duration) {
        self.lastmin.add(sample);
        self.n += 1;
        if sample > self.peak {
            self.peak = sample;
        }
        self.curr = self.lastmin.get_total().avg();
        self.avg = Duration::from_nanos(((self.avg.as_nanos() as i64 * (self.n - 1) + self.curr.as_nanos() as i64) / self.n) as u64);
    }
}

pub type ReplProxyAPI = &'static str;

/// replicatedTargetInfo struct represents replication info on a target
#[derive(Debug, Clone, Default)]
pub struct ReplicatedTargetInfo {
    pub arn: String,
    pub size: i64,
    pub duration: Duration,
    pub replication_action: ReplicationAction, // full or metadata only
    pub op_type: replication::Type,            // whether incoming replication, existing object, healing etc..
    pub replication_status: replication::StatusType,
    pub prev_replication_status: replication::StatusType,
    pub version_purge_status: VersionPurgeStatusType,
    pub resync_timestamp: String,
    pub replication_resynced: bool, // true only if resync attempted for this target
    pub endpoint: String,
    pub secure: bool,
    pub err: Option<Arc<Error>>, // replication error if any
}

impl ReplicatedTargetInfo {
    /// Empty returns true for a target if arn is empty
    pub fn empty(&self) -> bool {
        self.arn.is_empty()
    }
}

#[derive(Default)]
pub struct ReplStat {
    pub arn: String,
    pub completed: bool,
    pub pending: bool,
    pub failed: bool,
    pub op_type: replication::Type,
    // transfer size
    pub transfer_size: i64,
    // transfer duration
    pub transfer_duration: Duration,
    pub endpoint: String,
    pub secure: bool,
    pub err: Option<Error>,
}

impl Clone for ReplStat {
    fn clone(&self) -> Self {
        ReplStat {
            arn: self.arn.clone(),
            completed: self.completed,
            pending: self.pending,
            failed: self.failed,
            op_type: self.op_type,
            transfer_size: self.transfer_size,
            transfer_duration: self.transfer_duration,
            endpoint: self.endpoint.clone(),
            secure: self.secure,
            err: clone_err(&self.err),
        }
    }
}

impl ReplStat {
    pub fn endpoint(&self) -> String {
        let rs = self;
        let mut scheme = "http";
        if rs.secure {
            scheme = "https";
        }
        scheme.to_string() + "://" + &rs.endpoint
    }

    /// The statistics of a target after a status change; empty when the change does not count.
    pub fn of_change(target: &ReplicatedTargetInfo, status: replication::StatusType, prev_status: replication::StatusType) -> Self {
        let mut stat = Self::default();
        let counted = if status == *replication::PENDING {
            target.op_type.is_data_replication() && prev_status != status
        } else if status == *replication::COMPLETED {
            target.op_type.is_data_replication()
        } else if status == *replication::FAILED {
            target.op_type.is_data_replication() && prev_status == *replication::PENDING
        } else {
            status == *replication::REPLICA && target.op_type == replication::OBJECT_REPLICATION_TYPE
        };
        if !counted {
            return stat;
        }
        let is_replica = status == *replication::REPLICA;
        stat.endpoint = if is_replica { String::new() } else { target.endpoint.clone() };
        stat.secure = !is_replica && target.secure;
        stat.transfer_size = target.size;
        stat.arn = target.arn.clone();
        stat.transfer_duration = if status == *replication::PENDING || is_replica { Duration::ZERO } else { target.duration };
        stat.op_type = target.op_type;
        stat.completed = status == *replication::COMPLETED;
        stat.pending = status == *replication::PENDING;
        stat.failed = status == *replication::FAILED;
        if stat.failed {
            stat.err = clone_err(&target.err);
        }
        stat
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ResyncOpts {
    pub bucket: String,
    pub arn: String,
    pub resync_id: String,
    pub resync_before: Timestamp,
}

/// ResyncStatusType status of resync operation
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResyncStatusType(pub i32);

/// TargetReplicationResyncStatus status of resync of bucket for a specific target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TargetReplicationResyncStatus {
    #[serde(rename = "startTime", alias = "st")]
    pub start_time: Timestamp,
    #[serde(rename = "lastUpdated", alias = "lst")]
    pub last_update: Timestamp,
    /// Resync ID assigned to this reset
    #[serde(rename = "resyncID", alias = "id")]
    pub resync_id: String,
    /// ResyncBeforeDate - resync all objects created prior to this date
    #[serde(rename = "resyncBeforeDate", alias = "rdt")]
    pub resync_before_date: Timestamp,
    /// Status of resync operation
    #[serde(rename = "resyncStatus", alias = "rst")]
    pub resync_status: ResyncStatusType,
    /// Failed size in bytes
    #[serde(rename = "failedReplicationSize", alias = "fs")]
    pub failed_size: i64,
    /// Total number of failed operations
    #[serde(rename = "failedReplicationCount", alias = "frc")]
    pub failed_count: i64,
    /// Completed size in bytes
    #[serde(rename = "completedReplicationSize", alias = "rs")]
    pub replicated_size: i64,
    /// Total number of failed operations
    #[serde(rename = "replicationCount", alias = "rrc")]
    pub replicated_count: i64,
    /// Last bucket/object replicated.
    #[serde(skip, default)]
    pub bucket: String, // json:"-" msg:"bkt"
    #[serde(skip, default)]
    pub object: String, // json:"-" msg:"obj"
    #[serde(skip, default)]
    pub error: Option<Arc<Error>>, // json:"-" msg:"-"
}

/// ResyncPending - resync pending
pub const RESYNC_PENDING: ResyncStatusType = ResyncStatusType(1);

/// ResyncStarted -  resync in progress
pub const RESYNC_STARTED: ResyncStatusType = ResyncStatusType(3);

/// ResyncCompleted -  resync finished
pub const RESYNC_COMPLETED: ResyncStatusType = ResyncStatusType(4);

/// ResyncFailed -  resync failed
pub const RESYNC_FAILED: ResyncStatusType = ResyncStatusType(5);

/// ResyncCanceled - resync canceled
pub const RESYNC_CANCELED: ResyncStatusType = ResyncStatusType(2);

pub struct CaseInsensitiveMap<'a>(pub &'a HashMap<String, String>);

impl<'a> CaseInsensitiveMap<'a> {
    /// Lookup map entry case insensitively.
    pub fn lookup(&self, key: &str) -> (String, bool) {
        let metadata = self.0;
        if metadata.is_empty() {
            return ("".to_string(), false);
        }
        for k in [
            key.to_string(),
            key.to_lowercase(),
            xhttp::hdr::canonical_key(key),
        ] {
            if let Some(value) = metadata.get(&k) {
                return (value.clone(), true);
            }
        }
        ("".to_string(), false)
    }
}

/// Where a multipart replication writes to: the client of the target, and the bucket and object on it.
pub struct UploadTarget<'a> {
    pub config: &'static ConfigState,
    pub ctx: &'a Ctx,
    pub core: &'a s3c::Core,
    pub bucket: &'a str,
    pub object: &'a str,
}

/// Replication of one object version as a multipart upload to the target, part by part as the version is stored.
pub struct MultipartReplication<'a> {
    target: UploadTarget<'a>,
    source: &'a ObjectInfo,
    options: s3c::PutObjectOptions,
    upload_id: String,
}

impl<'a> MultipartReplication<'a> {
    pub fn new(target: UploadTarget<'a>, source: &'a ObjectInfo, mut options: s3c::PutObjectOptions) -> Self {
        // new multipart must not set mtime as it may lead to erroneous cleanups at various intervals.
        options.internal.source_m_time = Timestamp::default(); // this value is saved properly in CompleteMultipartUpload()
        Self { target, source, options, upload_id: String::new() }
    }

    /// Uploads the parts read from `reader`; an upload that fails is aborted at the target.
    pub async fn replicate(mut self, reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin)) -> Result<()> {
        if !self.begin().await? {
            return Ok(());
        }
        let uploaded = self.upload(reader).await;
        if uploaded.is_err() {
            // block and abort remote upload upon failure.
            self.abort().await;
        }
        uploaded
    }

    /// Starts the upload; false when the target already holds the version (precondition failed), so there is nothing to upload.
    async fn begin(&mut self) -> Result<bool> {
        let mut started = Ok(false);
        for _ in 0..UPLOAD_ATTEMPTS {
            let attempt_ctx = self.target.ctx.with_timeout(Duration::from_secs(60));
            let response = self.target.core.new_multipart_upload(&attempt_ctx, self.target.bucket, self.target.object, self.options.clone()).await;
            attempt_ctx.cancel();
            match response {
                Ok(upload_id) => {
                    self.upload_id = upload_id;
                    return Ok(true);
                }
                Err(error) if s3c::to_error_response(&error).code == "PreconditionFailed" => return Ok(false),
                Err(error) => started = Err(error),
            }
            retry_pause().await;
        }
        started
    }

    async fn upload(&self, reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin)) -> Result<()> {
        let mut uploaded_parts: Vec<s3c::CompletePart> = Vec::with_capacity(self.source.parts.len());
        for part in &self.source.parts {
            uploaded_parts.push(self.upload_part(&mut *reader, part).await?);
        }
        self.complete(uploaded_parts).await
    }

    async fn upload_part(&self, reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin), part: &ObjectPartInfo) -> Result<s3c::CompletePart> {
        let ssec = crypto::SSEC.is_encrypted(&self.source.user_defined);
        let size = if ssec { part.size } else { part.actual_size };
        let mut hashed = hash::new_reader(self.target.ctx, Box::new(PartReader::new(reader, size)), hash::Options { size, actual_size: part.actual_size, ..Default::default() })?;
        let options = s3c::PutObjectPartOptions {
            sse: self.options.server_side_encryption.clone(),
            custom_header: self.part_header(ssec, part).await,
            ..Default::default()
        };
        let upload = s3lite_s3client::UploadRef::new(self.target.bucket, self.target.object, &self.upload_id);
        let uploaded = self.target.core.put_object_part(self.target.ctx, s3lite_s3client::PartUpload::new(upload, part.number as i32, &mut s3lite_rt::io::BlockingRead(&mut hashed), size), options).await?;
        if uploaded.size != size {
            return Err(anyhow!("ssec({}): Part size mismatch: got {}, want {}", ssec, uploaded.size, size));
        }
        Ok(s3c::CompletePart {
            part_number: uploaded.part_number,
            e_tag: uploaded.e_tag.clone(),
            checksum_crc32: uploaded.checksum_crc32.clone(),
            checksum_crc32_c: uploaded.checksum_crc32_c.clone(),
            checksum_sha1: uploaded.checksum_sha1.clone(),
            checksum_sha256: uploaded.checksum_sha256.clone(),
            checksum_crc64_nvme: uploaded.checksum_crc64_nvme,
            ..Default::default()
        })
    }

    async fn part_header(&self, ssec: bool, part: &ObjectPartInfo) -> s3c::Header {
        let mut header = s3c::Header::default();
        header.add_entry(xhttp::SRV_SOURCE_REPLICATION_REQUEST, "true");
        if !ssec {
            let (checksums, _) = get_crc_meta(self.target.config, self.source, part.number as i32, None).await;
            for (name, value) in &checksums {
                header.add_entry(name, value);
            }
        }
        header
    }

    async fn complete(&self, parts: Vec<s3c::CompletePart>) -> Result<()> {
        // really big value but its okay on heavily loaded systems. This is just tail end timeout.
        let timeout_ctx = self.target.ctx.with_timeout(Duration::from_secs(10 * 60));
        let options = s3c::PutObjectOptions {
            user_metadata: self.completion_metadata().await,
            internal: s3c::AdvancedPutOptions {
                source_m_time: self.source.mod_time,
                source_e_tag: self.source.e_tag.clone(),
                // always set this to distinguish between a mirroring client replication and serverside
                replication_request: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let upload = s3lite_s3client::UploadRef::new(self.target.bucket, self.target.object, &self.upload_id);
        let completed = self.target.core.complete_multipart_upload(&timeout_ctx, upload, parts, options).await;
        timeout_ctx.cancel();
        completed.map(drop)
    }

    async fn completion_metadata(&self) -> HashMap<String, String> {
        let user_defined = &self.source.user_defined;
        let actual_size = user_defined.get(&format!("{RESERVED_METADATA_PREFIX}actual-size")).cloned().unwrap_or_default();
        let mut metadata = HashMap::from([(xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE.to_string(), actual_size)]);
        if crypto::SSEC.is_encrypted(user_defined)
            && let Some(checksum) = user_defined.get(REPLICATION_SSEC_CHECKSUM_HEADER).filter(|checksum| !checksum.is_empty()) {
                metadata.insert(REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), checksum.clone());
            }
        if !self.source.checksum.is_empty() {
            let (checksums, _) = get_crc_meta(self.target.config, self.source, 0, None).await;
            metadata.extend(checksums.into_iter().map(|(name, value)| (name, value.split('-').next().unwrap_or("").to_string())));
        }
        metadata
    }

    async fn abort(&self) {
        for _ in 0..UPLOAD_ATTEMPTS {
            let attempt_ctx = self.target.ctx.with_timeout(Duration::from_secs(60));
            let aborted = self.target.core.abort_multipart_upload(&attempt_ctx, self.target.bucket, self.target.object, &self.upload_id).await;
            attempt_ctx.cancel();
            if aborted.is_ok() {
                return;
            }
            retry_pause().await;
        }
    }
}

pub async fn put_replication_opts(config: &'static ConfigState, _ctx: &Ctx, storage_class: &str, obj_info: &ObjectInfo) -> Result<(s3c::PutObjectOptions, bool)> {
    ReplicaPutOptions::new(obj_info)?.build(config, storage_class).await
}

/// isStandardHeader returns true if header is a supported header and not a custom header
pub fn is_standard_header(match_header_key: &str) -> bool {
    equals(match_header_key, &STANDARD_HEADERS)
}

// time.Parse(time.RFC3339Nano, s) helper
pub fn parse_rfc3339_nano(text: &str) -> Result<Timestamp> {
    Ok(Timestamp(DateTime::parse_from_rfc3339(text)?.with_timezone(&Utc)))
}

/// gets replication config associated to a given bucket name.
pub async fn get_replication_config(buckets: &BucketsState, ctx: &Ctx, bucket_name: &str) -> Result<Option<replication::Config>> {
    let (r_cfg, _) = match buckets.bucket_metadata_sys.get_replication_config(ctx, bucket_name).await {
        Ok(config) => config,
        Err(error) => {
            if !s3lite_errkit::has(&error, &BucketReplicationConfigNotFound { bucket: bucket_name.to_string(), ..Default::default() }) {
                return Err(error);
            }
            return Ok(None);
        }
    };
    Ok(Some(r_cfg.as_ref().clone()))
}

/// Returns parsed target config. If KMS is configured, remote target is decrypted
pub async fn parse_bucket_target_config(config: &ConfigState, bucket: &str, cdata: &[u8], cmetadata: &[u8]) -> Result<Option<admin_types::BucketTargets>> {
    let mut data: Vec<u8>;
    if cdata.is_empty() {
        return Ok(None);
    }
    data = cdata.to_vec();
    // json := jsoniter.ConfigCompatibleWithStandardLibrary
    if !cmetadata.is_empty() {
        let mut metadata: HashMap<String, String> = serde_json::from_slice(cmetadata)?;
        rekey_metadata(&mut metadata, MetaPrefix::S3lite);
        if crypto::S3.is_encrypted(&metadata) {
            data = decrypt_bucket_metadata(
                config,
                cdata,
                bucket,
                &metadata,
                kms::Context::from([
                    (bucket.to_string(), bucket.to_string()),
                    (BUCKET_TARGETS_FILE.to_string(), BUCKET_TARGETS_FILE.to_string()),
                ]),
            )
            .await?;
        }
    }

    let targets: admin_types::BucketTargets = serde_json::from_slice(&data)?;
    Ok(Some(targets))
}

/// The replication statistics of the process, through their narrow ports; panics when `initBackgroundReplication` has not run yet.
pub fn current_replication_stats(replication: &ReplState) -> Arc<dyn ReplicationStatsHandle> {
    replication.replication_stats.svc_arc().expect("replication stats not initialised")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ReplicationAction(pub &'static str);

/// How often the start and the abort of an upload are tried.
const UPLOAD_ATTEMPTS: usize = 3;

/// Standard headers that needs to be extracted from User metadata.
pub static STANDARD_HEADERS: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![
    xhttp::CONTENT_TYPE,
    xhttp::CACHE_CONTROL,
    xhttp::CONTENT_ENCODING,
    xhttp::CONTENT_LANGUAGE,
    xhttp::CONTENT_DISPOSITION,
    xhttp::AMZ_STORAGE_CLASS,
    xhttp::AMZ_OBJECT_TAGGING,
    xhttp::AMZ_BUCKET_REPLICATION_STATUS,
    xhttp::AMZ_OBJECT_LOCK_MODE,
    xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE,
    xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD,
    xhttp::AMZ_TAG_COUNT,
    xhttp::AMZ_SERVER_SIDE_ENCRYPTION,
]);

/// Builds the options a replica is written with from the metadata of its source version.
struct ReplicaPutOptions<'a> {
    source: &'a ObjectInfo,
    headers: CaseInsensitiveMap<'a>,
    ssec: bool,
    options: s3c::PutObjectOptions,
}

impl<'a> ReplicaPutOptions<'a> {
    fn new(source: &'a ObjectInfo) -> Result<Self> {
        let ssec = crypto::SSEC.is_encrypted(&source.user_defined);
        // An SSE-C object is replicated as raw ciphertext, and the replication
        // headers carry no compression state. Sending a compressed SSE-C object
        // would land a replica that decrypts to an S2 stream instead of the
        // object, so fail loudly instead of writing a wrong replica.
        if ssec && source.is_compressed() {
            return Err(anyhow!("replication of a compressed SSE-C object is not supported: {}/{}({})", source.bucket, source.name, source.version_id));
        }
        Ok(Self { source, headers: CaseInsensitiveMap(&source.user_defined), ssec, options: s3c::PutObjectOptions::default() })
    }

    /// The options and whether the replica is written as a multipart upload.
    async fn build(mut self, config: &'static ConfigState, storage_class: &str) -> Result<(s3c::PutObjectOptions, bool)> {
        self.copy_user_metadata();
        let multipart = self.add_checksum(config).await;
        self.set_base_options(storage_class);
        self.set_tags()?;
        self.set_content_headers();
        self.set_retention()?;
        self.set_legal_hold()?;
        self.set_encryption()?;
        Ok((self.options, multipart))
    }

    fn copy_user_metadata(&mut self) {
        for (key, value) in &self.source.user_defined {
            let sse_header = VALID_SSE_REPLICATION_HEADERS.get(key.as_str());
            // In case of SSE-C objects copy the allowed internal headers as well
            if (!self.ssec || sse_header.is_none()) && (has_internal_prefix(key) || is_standard_header(key)) {
                continue;
            }
            let name = sse_header.map_or_else(|| key.clone(), |header| header.to_string());
            self.options.user_metadata.insert(name, value.clone());
        }
    }

    async fn add_checksum(&mut self, config: &'static ConfigState) -> bool {
        let source = self.source;
        let multipart = source.is_multipart();
        if source.checksum.is_empty() {
            return multipart;
        }
        if self.ssec {
            // Add encrypted CRC to metadata for SSE-C objects.
            self.options.user_metadata.insert(REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), base64::engine::general_purpose::STANDARD.encode(&source.checksum));
            return multipart;
        }
        let (checksums, from_parts) = get_crc_meta(config, source, 0, None).await;
        // For objects where checksum is full object, it will be the same.
        // Therefore, we use the cheaper PutObject replication.
        let full_object = checksums.get(xhttp::AMZ_CHECKSUM_TYPE).map(std::string::String::as_str) == Some(xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT);
        self.options.user_metadata.extend(checksums);
        from_parts && (multipart || !full_object)
    }

    fn set_base_options(&mut self, storage_class: &str) {
        let source = self.source;
        let standard_class = source.storage_class == storageclass::STANDARD || source.storage_class == storageclass::RRS;
        self.options.storage_class = if storage_class.is_empty() && standard_class { source.storage_class.clone() } else { storage_class.to_string() };
        self.options.content_type = source.content_type.clone();
        self.options.content_encoding = source.content_encoding.clone();
        self.options.expires = source.expires;
        self.options.internal = s3c::AdvancedPutOptions {
            source_version_id: source.version_id.clone(),
            replication_status: s3c::REPLICATION_STATUS_REPLICA,
            source_m_time: source.mod_time,
            source_e_tag: source.e_tag.clone(),
            replication_request: true, // always set this to distinguish between a mirroring client replication and serverside
            ..Default::default()
        };
    }

    fn set_tags(&mut self) -> Result<()> {
        if !self.source.user_tags.is_empty()
            && let Ok(tag) = tags::parse_object_tags(&self.source.user_tags) {
                self.options.user_tags = tag.to_map();
            }
        self.options.internal.tagging_timestamp = replication_tagging_timestamp(self.source)?;
        Ok(())
    }

    fn set_content_headers(&mut self) {
        let fields = [
            (xhttp::CONTENT_LANGUAGE, &mut self.options.content_language),
            (xhttp::CONTENT_DISPOSITION, &mut self.options.content_disposition),
            (xhttp::CACHE_CONTROL, &mut self.options.cache_control),
        ];
        for (header, field) in fields {
            if let (value, true) = self.headers.lookup(header) {
                *field = value;
            }
        }
    }

    fn set_retention(&mut self) -> Result<()> {
        let (mode, has_mode) = self.headers.lookup(xhttp::AMZ_OBJECT_LOCK_MODE);
        let (retain_date, has_retain_date) = self.headers.lookup(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE);
        if has_mode {
            self.options.mode = s3c::RetentionMode(mode);
        }
        // A removed retention is stored as an empty or absent mode and date; it is
        // sent as a value-less update that still carries its ordering timestamp.
        if has_retain_date && !retain_date.is_empty() {
            self.options.retain_until_date = amztime::iso8601_parse(&retain_date)?;
        }
        let recorded = self.recorded_timestamp(OBJECT_LOCK_RETENTION_TIMESTAMP)?;
        if has_mode || has_retain_date || recorded.is_some() {
            // Send the ordering timestamp whenever the version carries one, even for a
            // removal whose value keys are absent (the shape a retransmit PUT leaves),
            // so the next hop can order the removal instead of keeping obsolete
            // retention.
            self.options.internal.retention_timestamp = recorded.unwrap_or(self.source.mod_time);
        }
        Ok(())
    }

    fn set_legal_hold(&mut self) -> Result<()> {
        let (hold, found) = self.headers.lookup(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD);
        if found {
            self.options.legal_hold = s3c::LegalHoldStatus(hold);
            // set legalhold timestamp in opts
            self.options.internal.legalhold_timestamp = self.recorded_timestamp(OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP)?.unwrap_or(self.source.mod_time);
        }
        Ok(())
    }

    fn set_encryption(&mut self) -> Result<()> {
        if crypto::S3.is_encrypted(&self.source.user_defined) {
            self.options.server_side_encryption = Some(encrypt::new_sse());
        }
        if crypto::S3KMS.is_encrypted(&self.source.user_defined) {
            // If KMS key ID replication is enabled (as by default)
            // we include the object's KMS key ID. In any case, we
            // always set the SSE-KMS header. If no KMS key ID is
            // specified, s3.lite is supposed to use whatever default
            // config applies on the site or bucket.
            let key_id = if kms::replicate_key_id() { self.source.kms_key_id() } else { String::new() };
            self.options.server_side_encryption = Some(encrypt::new_ssekms(&key_id, None));
        }
        Ok(())
    }

    /// The ordering timestamp the source records under the reserved metadata `name`, if it records one.
    fn recorded_timestamp(&self, name: &str) -> Result<Option<Timestamp>> {
        let recorded = self.source.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{name}"));
        recorded.map(|text| parse_rfc3339_nano(text)).transpose()
    }
}

/// Waits a random time of up to a second before the next attempt.
async fn retry_pause() {
    let jitter_nanos = rand::RngExt::random_range(&mut rand::rng(), 0..1_000_000_000u64);
    tokio::time::sleep(Duration::from_nanos(jitter_nanos)).await;
}

pub async fn get_crc_meta(config: &'static ConfigState, oi: &ObjectInfo, part_num: i32, headers: Option<&::http::HeaderMap>) -> (HashMap<String, String>, bool) {
    let mut metadata: HashMap<String, String> = HashMap::new();
    let hdr = headers.cloned().unwrap_or_default();
    let (cs, is_mp) = oi.decrypt_checksums(config, part_num, &hdr).await;
    let cs = cs.unwrap_or_default();
    for (k, value) in cs.iter() {
        if k == xhttp::AMZ_CHECKSUM_TYPE {
            continue;
        }
        let cktype = hash::checksum_string_to_type(k);
        if cktype.is_set() {
            metadata.insert(cktype.key(), value.clone());
            metadata.insert(xhttp::AMZ_CHECKSUM_ALGO.to_string(), cktype.string());
            // Without the type the target creates a COMPOSITE multipart
            // upload and rejects the full object CRC on completion.
            if is_mp && cktype.can_merge() && cs.get(xhttp::AMZ_CHECKSUM_TYPE).map(std::string::String::as_str) == Some(xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT) {
                metadata.insert(xhttp::AMZ_CHECKSUM_TYPE.to_string(), xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT.to_string());
            }
        }
    }
    (metadata, is_mp)
}

// Go's io.LimitReader(r, n) over a borrowed io.Reader, as the synchronous Read + Send source hash::NewReader wants.
// TODO(port): the borrow is erased (the hash reader is consumed by PutObjectPart before `r` goes out of scope) and
// each read blocks the current thread on the async source.
pub struct PartReader {
    source: *mut (dyn tokio::io::AsyncRead + Send + Unpin + 'static),
    remaining: i64,
}

impl PartReader {
    pub fn new(source: &mut (dyn tokio::io::AsyncRead + Send + Unpin), n: i64) -> PartReader {
        let source_pointer: *mut (dyn tokio::io::AsyncRead + Send + Unpin + 'static) = unsafe { std::mem::transmute(source as *mut (dyn tokio::io::AsyncRead + Send + Unpin)) };
        PartReader { source: source_pointer, remaining: n }
    }
}

impl std::io::Read for PartReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.remaining <= 0 || buffer.is_empty() {
            return Ok(0);
        }
        let max = std::cmp::min(buffer.len() as i64, self.remaining) as usize;
        let source: &mut (dyn tokio::io::AsyncRead + Send + Unpin) = unsafe { &mut *self.source };
        let n = s3lite_rt::block_on(tokio::io::AsyncReadExt::read(source, &mut buffer[..max]))?;
        self.remaining -= n as i64;
        Ok(n)
    }
}

impl hash::AnyReader for PartReader {}

// clone of an error value (anyhow::Error is not Clone)
pub fn clone_err<E: std::fmt::Display>(err: &Option<E>) -> Option<Error> {
    err.as_ref().map(|err| anyhow!("{err}"))
}

impl ResyncStatusType {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let output = bytes;
        Ok(msgp::append_int(output, self.0 as i64))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_int_bytes), &["ResyncStatusType"])
    }
}

impl TargetReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 11);
        output = msgp::append_string(output, "st");
        output = msgp::append_go_time(output, self.start_time.clone());
        output = msgp::append_string(output, "lst");
        output = msgp::append_go_time(output, self.last_update.clone());
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.resync_id);
        output = msgp::append_string(output, "rdt");
        output = msgp::append_go_time(output, self.resync_before_date.clone());
        output = msgp::append_string(output, "rst");
        output = self.resync_status.marshal_msg(output)?;
        output = msgp::append_string(output, "fs");
        output = msgp::append_int64(output, self.failed_size as i64);
        output = msgp::append_string(output, "frc");
        output = msgp::append_int64(output, self.failed_count as i64);
        output = msgp::append_string(output, "rs");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "rrc");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "bkt");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "obj");
        output = msgp::append_string(output, &self.object);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, TARGET_REPLICATION_RESYNC_STATUS_FIELDS)
    }

    fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_go_time_bytes), &["StartTime"])
    }

    fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_go_time_bytes), &["LastUpdate"])
    }

    fn decode_field_resync_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resync_id, msgp::read_string_bytes), &["ResyncID"])
    }

    fn decode_field_resync_before_date<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resync_before_date, msgp::read_go_time_bytes), &["ResyncBeforeDate"])
    }

    fn decode_field_resync_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.resync_status.unmarshal_msg(bytes), &["ResyncStatus"])
    }

    fn decode_field_failed_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_size, msgp::read_int64_bytes), &["FailedSize"])
    }

    fn decode_field_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_count, msgp::read_int64_bytes), &["FailedCount"])
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }
}

#[async_trait::async_trait]
impl ObjectRetentionGetter for TargetClient {
    async fn get_object_retention(&self, ctx: &Ctx, bucket_name: &str, object_name: &str, version_id: &str) -> Result<(Option<s3c::RetentionMode>, Option<Timestamp>)> {
        self.client.get_object_retention(ctx, bucket_name, object_name, version_id).await
    }
}

impl ResyncStatusType {
    pub fn is_valid(&self) -> bool {
        *self != NO_RESYNC
    }

    pub fn string(&self) -> String {
        match *self {
            RESYNC_STARTED => "Ongoing".to_string(),
            RESYNC_COMPLETED => "Completed".to_string(),
            RESYNC_FAILED => "Failed".to_string(),
            RESYNC_PENDING => "Pending".to_string(),
            RESYNC_CANCELED => "Canceled".to_string(),
            _ => "".to_string(),
        }
    }
}

impl std::fmt::Display for ResyncStatusType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

/// replicationTaggingTimestamp carries a recorded removal even when tags are
/// empty. Only legacy nonempty tags use ModTime; absence is not a tombstone.
pub fn replication_tagging_timestamp(obj_info: &ObjectInfo) -> Result<Timestamp> {
    let (stamp, ok) = CaseInsensitiveMap(&obj_info.user_defined).lookup(&format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}"));
    if ok {
        return parse_rfc3339_nano(&stamp);
    }
    if !obj_info.user_tags.is_empty() {
        return Ok(obj_info.mod_time);
    }
    Ok(Timestamp::default())
}

// A borrowed *GetObjectReader as the tokio AsyncRead that bandwidth.NewMonitoredReader wants.
// TODO(port): the borrow is erased; the caller keeps `gr` alive (and calls gr.Close()) after the monitored reader is done.
pub struct GrAsyncRead {
    gr: *mut GetObjectReader,
}

impl GrAsyncRead {
    pub fn new(gr: &mut GetObjectReader) -> GrAsyncRead {
        GrAsyncRead { gr: gr as *mut GetObjectReader }
    }
}

impl tokio::io::AsyncRead for GrAsyncRead {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        // SAFETY: the caller keeps `gr` alive until the monitored reader is done (see above).
        std::pin::Pin::new(unsafe { &mut *self.gr }).poll_read(cx, buffer)
    }
}


unsafe impl Send for PartReader {}
unsafe impl Send for GrAsyncRead {}

const TARGET_REPLICATION_RESYNC_STATUS_FIELDS: &[msgp::FieldDecoder<TargetReplicationResyncStatus>] = &[
    msgp::FieldDecoder { name: "st", bit: 0, decode: TargetReplicationResyncStatus::decode_field_start_time },
    msgp::FieldDecoder { name: "lst", bit: 0, decode: TargetReplicationResyncStatus::decode_field_last_update },
    msgp::FieldDecoder { name: "id", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_id },
    msgp::FieldDecoder { name: "rdt", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_before_date },
    msgp::FieldDecoder { name: "rst", bit: 0, decode: TargetReplicationResyncStatus::decode_field_resync_status },
    msgp::FieldDecoder { name: "fs", bit: 0, decode: TargetReplicationResyncStatus::decode_field_failed_size },
    msgp::FieldDecoder { name: "frc", bit: 0, decode: TargetReplicationResyncStatus::decode_field_failed_count },
    msgp::FieldDecoder { name: "rs", bit: 0, decode: TargetReplicationResyncStatus::decode_field_replicated_size },
    msgp::FieldDecoder { name: "rrc", bit: 0, decode: TargetReplicationResyncStatus::decode_field_replicated_count },
    msgp::FieldDecoder { name: "bkt", bit: 0, decode: TargetReplicationResyncStatus::decode_field_bucket },
    msgp::FieldDecoder { name: "obj", bit: 0, decode: TargetReplicationResyncStatus::decode_field_object },
];

/// objectRetentionGetter is the part of the replication target client used to confirm whether a
/// destination version still holds Object Lock retention.
#[async_trait::async_trait]
pub trait ObjectRetentionGetter: Send + Sync {
    async fn get_object_retention(&self, ctx: &Ctx, bucket_name: &str, object_name: &str, version_id: &str) -> Result<(Option<s3c::RetentionMode>, Option<Timestamp>)>;
}

/// NoResync - no resync in progress
pub const NO_RESYNC: ResyncStatusType = ResyncStatusType(0);

// validateReplicationDestinationOptions is used to configure the validation of the replication destination.
/// validateReplicationDestination uses this to configure the validation.
#[derive(Default)]
pub struct ValidateReplicationDestinationOptions {
    pub check_remote_bucket: bool,
    pub check_ready: bool,

    pub check_ready_err: dashmap::DashMap<String, Option<Arc<Error>>>, // sync.Map
}

/// validateReplicationDestination returns error if replication destination bucket missing or not configured
/// It also returns true if replication destination is same as this server.
pub async fn validate_replication_destination(app: &'static AppState, ctx: &Ctx, bucket: &str, r_cfg: &replication::Config, options: Option<&ValidateReplicationDestinationOptions>) -> (bool, APIError) {
    app.repl.bucket_target_sys.validate_replication_destination(ctx, bucket, r_cfg, options).await
}
