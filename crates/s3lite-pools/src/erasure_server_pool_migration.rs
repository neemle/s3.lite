//! PORT OF go-src/cmd/erasure-server-pool-migration.go (173 lines)
#![warn(unused_must_use)]
use anyhow::{Result, anyhow};
use crate::erasure_server_pool::ErasureServerPools;
use crate::erasure_server_pool_lifecycle::MigrationHistory;
use crate::pool_admin_types::RebalanceSrcReader;
use s3lite_erasure::cmd::disk_count;
use s3lite_ilm::lifecycle_actions::eval_action_from_lifecycle;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_metacache::cmd::{MetaCacheEntries, MetaCacheEntry, MetadataResolutionParams};
use s3lite_metacache::cmd::metacache_set::ListPathRawOptions;
use s3lite_multipart::erasure_multipart::{
    ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart5,
    ErasureObjectsErasureMultipart8,
};
use s3lite_multipart::erasure_multipart::complete_upload::ErasureObjectsErasureMultipart1;
use s3lite_objects::erasure::ErasureObjects;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::hubs::iam::policy;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, PartRef, UploadRef};
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    BucketConfigRules, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, HostDecrypter, ObjectIO,
    clone_mss, pools,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use s3lite_service_core::cmd::replication_types::get_replication_config;
use s3lite_service_core::internal::event;
use s3lite_types::cmd::{
    CompletePart, FileInfo, ObjectInfo, ObjectPartInfo, PartInfo, XL_STORAGE_FORMAT_FILE_V1,
    get_all_file_info_versions, is_data_movement_over_write_err, is_err_object_not_found,
    is_err_version_not_found, to_object_err,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::readers::{GetObjectReader, new_put_obj_reader};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use s3lite_types::reloc::xl_consts::{NULL_VERSION_ID, XL_STORAGE_FORMAT_FILE};
use s3lite_xl_storage::cmd::disk;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::replication;
use crate::internal::bucket::versioning;
use crate::internal::hash;
use crate::internal::http as xhttp;

// Go ctx.Err(): the context here is a CancellationToken
fn context_error(ctx: &Ctx) -> Option<Error> {
    if ctx.is_cancelled() {
        Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled))
    } else {
        None
    }
}


pub fn migration_version_key(version_id: &str) -> String {
    if version_id.is_empty() || version_id == NULL_VERSION_ID {
        return NULL_VERSION_ID.to_string();
    }
    version_id.to_string()
}

// MovedVersions names the versions of one object that a data movement walk saw in its source pool.
#[derive(Clone, Copy)]
pub struct MovedVersions<'a> {
    pub object: ObjectRef<'a>,
    pub source: usize,
    pub versions: &'a [FileInfo],
}

// What one source drive says about the versions of an object.
pub enum DriveReading {
    // The drive is not reachable, it takes no part in the proof of absence.
    Offline,
    // The versions the drive holds, none when it proves physical absence.
    Readable(Vec<FileInfo>),
    // The drive's metadata cannot be trusted as proof.
    Failed(Error),
}

// DriveVersionReader reads the version list of one object from one drive.
pub struct DriveVersionReader<'a> {
    ctx: &'a Ctx,
    object: ObjectRef<'a>,
    disk: &'a Arc<dyn StorageAPI>,
}

impl DriveVersionReader<'_> {
    async fn read(&self) -> DriveReading {
        match self.disk.read_xl(self.ctx, self.object.bucket.to_string(), self.object.object.to_string(), false).await {
            Ok(raw) => self.decode(raw.buf.as_deref().unwrap_or_default()),
            Err(err) => self.read_failed(err).await,
        }
    }

    // allParts=false omits part details, not free versions. Decode every
    // version before concluding absence, so corrupt metadata fails closed.
    fn decode(&self, buf: &[u8]) -> DriveReading {
        match get_all_file_info_versions(buf, self.object.bucket, self.object.object, false) {
            Ok(file_info_versions) => DriveReading::Readable(file_info_versions.versions),
            Err(err) => DriveReading::Failed(err),
        }
    }

    async fn read_failed(&self, err: Error) -> DriveReading {
        if s3lite_errkit::has(&err, &StorageError::DiskNotFound) {
            DriveReading::Offline
        } else if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
            self.confirm_absence().await
        } else if s3lite_errkit::has(&err, &StorageError::VolumeNotFound) {
            DriveReading::Readable(Vec::new())
        } else {
            DriveReading::Failed(err)
        }
    }

    // ReadXL also returns NotFound for an empty xl.meta, and may
    // ignore legacy metadata. Confirm physical absence before using
    // that result as progress. This does not descend into child keys.
    // Both reads run in parallel across drives, once per object.
    async fn confirm_absence(&self) -> DriveReading {
        let path = StoragePath::new(self.object.bucket.to_string(), self.object.object.to_string());
        let entries = match self.disk.list_dir(self.ctx, String::new(), path, -1).await {
            Ok(entries) => entries,
            Err(err) if s3lite_errkit::has(&err, &StorageError::DiskNotFound) => return DriveReading::Offline,
            Err(err) if !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::VolumeNotFound) => {
                return DriveReading::Failed(err);
            }
            Err(_) => Vec::new(),
        };
        if entries.iter().any(|entry| entry == XL_STORAGE_FORMAT_FILE || entry == XL_STORAGE_FORMAT_FILE_V1) {
            return DriveReading::Failed(anyhow::Error::new(StorageError::FileCorrupt));
        }
        DriveReading::Readable(Vec::new())
    }
}

// Takes the versions that the drives hold out of the absent ones; returns how many drives are offline, or the failure
// of the first drive whose metadata cannot be trusted.
fn tally_readings(readings: Vec<DriveReading>, absent: &mut HashSet<String>, object: ObjectRef<'_>) -> Result<usize> {
    let mut offline_count = 0;
    for reading in readings {
        match reading {
            DriveReading::Failed(err) => return Err(to_object_err(err, &[object.bucket, object.object])),
            DriveReading::Readable(stored) => remove_held_versions(absent, &stored),
            DriveReading::Offline => offline_count += 1,
        }
    }
    Ok(offline_count)
}

// The versions that a drive still holds are not absent.
fn remove_held_versions(absent: &mut HashSet<String>, stored: &[FileInfo]) {
    for version in stored {
        absent.remove(&migration_version_key(&version.version_id));
    }
}

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureServerPoolMigration1 {
    // migrationReadQuorum requires enough online drives to intersect every
    // committed write quorum. All of those drives must be checked: a minority
    // remnant still prevents progress. Unknown set geometry tolerates no outages.
    fn migration_read_quorum(&self, disk_count: usize) -> usize;
    // The drives of the set, and how many of them must be online.
    fn drives_to_check(&self, object: ObjectRef<'_>) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, usize)>;
    // countAbsentMigrationVersions counts snapshot versions that no online source drive
    // holds anymore, including free versions. A pool-level NotFound is insufficient:
    // the ordinary read path can return it for inconsistent metadata. Only readable
    // per-drive metadata (or physical absence) proves progress for another walk.
    // The caller holds the object's writer lock while checking the source.
    async fn count_absent_migration_versions(&self, ctx: &Ctx, object: ObjectRef<'_>, versions: &[FileInfo]) -> Result<usize>;
}

impl ErasureObjectsErasureServerPoolMigration1 for ErasureObjects {
    // migrationReadQuorum requires enough online drives to intersect every
    // committed write quorum. All of those drives must be checked: a minority
    // remnant still prevents progress. Unknown set geometry tolerates no outages.
    fn migration_read_quorum(&self, disk_count: usize) -> usize {
        if self.set_drive_count == 0 || self.set_drive_count != disk_count || self.default_parity_count > self.set_drive_count / 2 {
            return disk_count;
        }
        self.default_r_quorum()
    }

    // The drives of the set, and how many of them must be online.
    fn drives_to_check(&self, object: ObjectRef<'_>) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, usize)> {
        let disks = self.get_disks();
        if disks.is_empty() {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[object.bucket, object.object]));
        }
        let read_quorum = self.migration_read_quorum(disks.len());
        Ok((disks, read_quorum))
    }

    // countAbsentMigrationVersions counts snapshot versions that no online source drive
    // holds anymore, including free versions. A pool-level NotFound is insufficient:
    // the ordinary read path can return it for inconsistent metadata. Only readable
    // per-drive metadata (or physical absence) proves progress for another walk.
    // The caller holds the object's writer lock while checking the source.
    async fn count_absent_migration_versions(&self, ctx: &Ctx, object: ObjectRef<'_>, versions: &[FileInfo]) -> Result<usize> {
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        if versions.is_empty() {
            return Ok(0);
        }
        let mut absent: HashSet<String> = versions.iter().map(|version| migration_version_key(&version.version_id)).collect();
        let (disks, read_quorum) = self.drives_to_check(object)?;
        // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
        let readings = futures::future::join_all(disks.iter().map(|disk| async move {
            match disk {
                Some(disk) => DriveVersionReader { ctx, object, disk }.read().await,
                None => DriveReading::Offline,
            }
        })).await;
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        let offline_count = tally_readings(readings, &mut absent, object)?;
        if disks.len() - offline_count < read_quorum {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[object.bucket, object.object]));
        }
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        Ok(absent.len())
    }
}

impl ErasureServerPools {
    // countAbsentMigrationVersions checks ignored walk entries without authorizing
    // their deletion. A concurrent client delete may have uncovered child keys.
    pub async fn count_absent_migration_versions(&self, ctx: &Ctx, moved: MovedVersions<'_>) -> Result<usize> {
        if let Some(error) = context_error(ctx) {
            return Err(error);
        }
        if moved.versions.is_empty() {
            return Ok(0);
        }
        let object = encode_dir_object(moved.object.object);
        let lk = self.new_ns_lock(moved.object.bucket, &object);
        let lkctx = match lk.get_lock(ctx, &self.deps.operation_timeout).await {
            Ok(lkctx) => lkctx,
            Err(error) => {
                if let Some(cerr) = context_error(ctx) {
                    return Err(cerr);
                }
                return Err(error);
            }
        };
        let res = self.server_pools[moved.source].get_hashed_set(&object).count_absent_migration_versions(&lkctx.context(), ObjectRef::new(moved.object.bucket, &object), moved.versions).await;
        lk.unlock_exclusive(lkctx);
        res
    }
}

// migrationObjectMetadata restores tags removed from the read representation.
// Keep the original revision, including ordered empty states, for the existing
// locked reconciliation at PUT or multipart completion. Moving is not a new
// tagging mutation, and the write must not modify the reader's metadata map.
pub fn migration_object_metadata(object_info: &ObjectInfo) -> HashMap<String, String> {
    let mut metadata = clone_mss(&object_info.user_defined);
    metadata.remove(xhttp::AMZ_OBJECT_TAGGING);
    if !object_info.user_tags.is_empty() {
        metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), object_info.user_tags.clone());
    }
    metadata
}

// ObjectCopy copies one version, which a data movement reads from its source pool, into the pools that stay.
pub struct ObjectCopy<'a> {
    pub pools: &'a ErasureServerPools,
    pub ctx: &'a Ctx,
    pub bucket: &'a str,
    pub source_pool: usize,
    pub object_info: &'a ObjectInfo,
    // The data movement that the errors name.
    pub label: &'static str,
    // Whether the checksums of the uploaded parts are kept.
    pub part_checksums: bool,
}

impl ObjectCopy<'_> {
    pub async fn run(&self, source: &mut GetObjectReader) -> Result<()> {
        let actual_size = self.object_info.get_actual_size()?;
        if self.object_info.is_multipart() {
            return self.copy_multipart(source).await;
        }
        self.copy_single(source, actual_size).await
    }

    fn wrapped(&self, call: &str, error: Error) -> Error {
        let message = format!("{}: {call} {error}", self.label);
        error.context(message)
    }

    fn hash_reader(&self, source: &mut GetObjectReader, limit: i64, size: i64, actual_size: i64) -> Result<Arc<hash::Reader>> {
        hash::new_reader(self.ctx, Box::new(RebalanceSrcReader::new(source, limit)), hash::Options { size, actual_size, ..Default::default() })
            .map(Arc::new)
            .map_err(|error| anyhow!("{}: hash.NewReader() {error}", self.label))
    }

    async fn copy_multipart(&self, source: &mut GetObjectReader) -> Result<()> {
        let info = self.object_info;
        // Completion repeats this check under the object write lock.
        self.pools.check_data_movement_copies(self.ctx, self.bucket, &encode_dir_object(&info.name), ObjectOptions {
            version_id: info.version_id.clone(), m_time: info.mod_time, src_pool_idx: self.source_pool as i32,
            ..Default::default()
        }).await?;
        let upload = self.pools.new_multipart_upload(self.ctx, self.bucket, &info.name, ObjectOptions {
            version_id: info.version_id.clone(),
            user_defined: migration_object_metadata(info),
            no_audit_log: true,
            data_movement: true,
            src_pool_idx: self.source_pool as i32,
            ..Default::default()
        }).await.map_err(|error| self.wrapped("NewMultipartUpload()", error))?;
        let uploaded = self.upload_parts(source, &upload.upload_id).await;
        let _ = self.pools.abort_multipart_upload(self.ctx, UploadRef::new(self.bucket, &info.name, &upload.upload_id), ObjectOptions { no_audit_log: true, ..Default::default() }).await;
        uploaded
    }

    async fn upload_parts(&self, source: &mut GetObjectReader, upload_id: &str) -> Result<()> {
        let info = self.object_info;
        let mut parts: Vec<CompletePart> = Vec::with_capacity(info.parts.len());
        for part in &info.parts {
            parts.push(self.upload_part(source, upload_id, part).await?);
        }
        let options = ObjectOptions {
            version_id: info.version_id.clone(),
            src_pool_idx: self.source_pool as i32,
            data_movement: true,
            m_time: info.mod_time,
            no_audit_log: true,
            ..Default::default()
        };
        match self.pools.complete_multipart_upload(self.ctx, UploadRef::new(self.bucket, &info.name, upload_id), parts, options).await {
            Err(error) => Err(self.wrapped("CompleteMultipartUpload()", error)),
            Ok(_) => Ok(()),
        }
    }

    async fn upload_part(&self, source: &mut GetObjectReader, upload_id: &str, part: &ObjectPartInfo) -> Result<CompletePart> {
        let hash_reader = self.hash_reader(source, part.size, part.size, part.actual_size)?;
        let part_index = part.index.clone();
        let options = ObjectOptions {
            preserve_e_tag: part.e_tag.clone(), // Preserve original ETag to ensure same metadata.
            index_cb: Some(Arc::new(move || {
                part_index.clone() // Preserve part Index to ensure decompression works.
            })),
            no_audit_log: true,
            ..Default::default()
        };
        let part_ref = PartRef { upload: UploadRef::new(self.bucket, &self.object_info.name, upload_id), part_id: part.number as i32 };
        let uploaded = self.pools.put_object_part(self.ctx, part_ref, &mut new_put_obj_reader(hash_reader), options).await.map_err(|error| self.wrapped("PutObjectPart()", error))?;
        Ok(self.complete_part(uploaded))
    }

    fn complete_part(&self, uploaded: PartInfo) -> CompletePart {
        if !self.part_checksums {
            return CompletePart { e_tag: uploaded.e_tag, part_number: uploaded.part_number, ..Default::default() };
        }
        CompletePart {
            e_tag: uploaded.e_tag,
            part_number: uploaded.part_number,
            checksum_crc32: uploaded.checksum_crc32,
            checksum_crc32_c: uploaded.checksum_crc32_c,
            checksum_sha256: uploaded.checksum_sha256,
            checksum_sha1: uploaded.checksum_sha1,
            ..Default::default()
        }
    }

    async fn copy_single(&self, source: &mut GetObjectReader, actual_size: i64) -> Result<()> {
        let info = self.object_info;
        let hash_reader = self.hash_reader(source, -1, info.size, actual_size)?;
        let index = info.parts[0].index.clone();
        let result = self.pools.put_object(self.ctx, ObjectRef::new(self.bucket, &info.name), &mut new_put_obj_reader(hash_reader), ObjectOptions {
            data_movement: true,
            src_pool_idx: self.source_pool as i32,
            version_id: info.version_id.clone(),
            m_time: info.mod_time,
            user_defined: migration_object_metadata(info),
            preserve_e_tag: info.e_tag.clone(), // Preserve original ETag to ensure same metadata.
            index_cb: Some(Arc::new(move || {
                index.clone() // Preserve part Index to ensure decompression works.
            })),
            no_audit_log: true,
            ..Default::default()
        }).await;
        match result {
            Err(error) => Err(self.wrapped("PutObject()", error)),
            Ok(_) => Ok(()),
        }
    }
}

// What a listing hands every entry it found to.
pub type MetaCacheEntryCallback = Arc<dyn Fn(MetaCacheEntry) -> futures::future::BoxFuture<'static, ()> + Send + Sync>;

// The options of the listing of a bucket (below a path) that hands the entries to the workers of a data movement.
// The callback blocks the lister until a worker ticket is available (Go: wk.Take() inside the callback), so the
// walk only ends after every entry it found has been taken by a worker.
pub fn data_movement_listing(disks: Vec<Option<Arc<dyn StorageAPI>>>, bucket: &str, path: &str, listing_quorum: i32, callback: MetaCacheEntryCallback) -> ListPathRawOptions {
    // How to resolve partial results.
    let mut resolver = MetadataResolutionParams {
        dir_quorum: listing_quorum, // make sure to capture all quorum ratios
        obj_quorum: listing_quorum, // make sure to capture all quorum ratios
        bucket: bucket.to_string(),
        ..Default::default()
    };
    let agreed_callback = callback.clone();
    ListPathRawOptions {
        disks,
        bucket: bucket.to_string(),
        path: path.to_string(),
        recursive: true,
        forward_to: String::new(),
        min_disks: listing_quorum,
        report_not_found: false,
        agreed: Some(Box::new(move |entry: MetaCacheEntry| agreed_callback(entry))),
        partial: Some(Box::new(move |entries: &mut MetaCacheEntries, _: &[Option<Error>]| -> futures::future::BoxFuture<'static, ()> {
            match entries.resolve(&mut resolver) {
                (Some(entry), true) => callback(entry),
                _ => Box::pin(async {}),
            }
        })),
        finished: None,
        ..Default::default()
    }
}

// BucketPolicy is the versioning, lifecycle, lock and replication configuration of a bucket, with which a walk of a
// pool that is being emptied (decommission or rebalance) decides what ILM does with a version.
pub struct BucketPolicy {
    bucket: String,
    pub versioning: Option<versioning::Versioning>,
    pub lifecycle: Option<Arc<lifecycle::Lifecycle>>,
    pub lifecycle_updated_at: Timestamp,
    retention: objectlock::Retention,
    replication: Option<replication::Config>,
}

// The ILM evaluation of one version.
pub struct EvaluatedVersion {
    pub event: lifecycle::Event,
    pub object_info: ObjectInfo,
    pub versioned: bool,
}

impl BucketPolicy {
    pub async fn load(pools: &ErasureServerPools, ctx: &Ctx, bucket: &str) -> Result<BucketPolicy> {
        let mut policy = BucketPolicy { bucket: bucket.to_string(), versioning: None, lifecycle: None, lifecycle_updated_at: Timestamp::default(), retention: objectlock::Retention::default(), replication: None };
        if bucket == pools.sys().meta() {
            return Ok(policy);
        }
        policy.versioning = Some(pools.deps.buckets.bucket_versioning_sys.get_value(bucket).await?);

        // Check if the current bucket has a configured lifecycle policy
        match pools.deps.buckets.bucket_metadata_sys.get_lifecycle_config(bucket).await {
            Ok((lifecycle_config, updated_at)) => {
                policy.lifecycle = Some(lifecycle_config);
                policy.lifecycle_updated_at = updated_at;
            }
            Err(err) if s3lite_errkit::has(&err, &BucketLifecycleNotFound { bucket: bucket.to_string(), ..Default::default() }) => {}
            Err(err) => return Err(err),
        }

        // Check if bucket is object locked.
        policy.retention = pools.deps.buckets.bucket_object_lock_sys.get_value(bucket).await?;

        policy.replication = get_replication_config(pools.deps.buckets, ctx, bucket).await?;
        Ok(policy)
    }

    // Evaluates the lifecycle rules on the version, after loading the tier history of its key; none without a
    // lifecycle configuration.
    pub async fn evaluate(&self, pools: &Arc<ErasureServerPools>, ctx: &Ctx, version: &FileInfo, history: &mut MigrationHistory) -> Option<EvaluatedVersion> {
        let lifecycle_config = self.lifecycle.as_ref()?;
        let (bucket, object) = (self.bucket.as_str(), version.name.as_str());
        history.load_tier(ctx, pools, bucket, object).await;
        let versioned = self.versioning.as_ref().is_some_and(|versioning| versioning.versioned(object));
        let object_info = version.to_object_info(&HostDecrypter(pools.deps.host), bucket, object, versioned);
        let event = eval_action_from_lifecycle(ctx, (**lifecycle_config).clone(), self.retention.clone(), self.replication.as_ref(), object_info.clone()).await;
        Some(EvaluatedVersion { event, object_info, versioned })
    }
}

// Reports how a step of a data movement went, with the number of bytes it moved.
pub type StopFn = Box<dyn Fn(i64, Option<&Error>) + Send + Sync>;

// Whether the error says that the version is gone or was overwritten by a client.
pub fn is_gone_or_overwritten(err: &Error) -> bool {
    is_err_object_not_found(err) || is_err_version_not_found(err) || is_data_movement_over_write_err(err)
}
