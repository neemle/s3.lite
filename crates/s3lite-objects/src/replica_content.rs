//! PORT OF go-src/cmd/replica-content.go (205 lines)
#![warn(unused_must_use)]
use crate::erasure::ErasureObjects;
use crate::erasure_object::{ObjectSnapshot, ReadWindow};
use s3lite_erasure::cmd::ReadAt;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{
    BucketConfigUpdates, HostDecrypter, ObjectIO, ObjectLockStateOps, cfg,
    enforce_retention_for_deletion, legal_hold_key, mode_key, new_get_object_reader,
    retain_until_key, stored_object_lock_state,
};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_types::cmd::{
    FileInfo, ObjectInfo, ObjectLocked, ObjectPartInfo, is_err_method_not_allowed,
    is_err_object_not_found, is_err_version_not_found,
};
use s3lite_types::domain::types::hasher;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_xl_storage::cmd::open;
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
use anyhow::anyhow;
use s3lite_service_core::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use sha2::Digest;
use s3lite_ctx::Ctx;
use crate::internal::crypto;
use crate::internal::hash::sha256;

// io.Copy(sha256, r): the size and SHA-256 of everything the reader yields.
async fn hash_replica_content(reader: &mut (dyn tokio::io::AsyncRead + Send + Unpin)) -> Result<(u64, Vec<u8>)> {
    let mut hasher = sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        match tokio::io::AsyncReadExt::read(reader, &mut buffer).await? {
            0 => break,
            read => {
                hasher.update(&buffer[..read]);
                total += read as u64;
            }
        }
    }
    Ok((total, hasher.finalize().to_vec()))
}

/// The size and SHA-256 of the content a replica opens; the reader is closed afterwards.
async fn digest_replica_content(open: &ReplicaContentOpenFn) -> Result<(u64, Vec<u8>)> {
    let mut content = open().await?;
    let digest = hash_replica_content(&mut *content.reader).await;
    let _ = content.close();
    digest
}

/// A replicated version about to replace stored data: its address, its metadata and a way to read its content.
pub struct IncomingReplica {
    pub bucket: String,
    pub object: String,
    pub info: ObjectInfo,
    pub open_content: ReplicaContentOpenFn,
}

/// A protected stored version next to the replica that wants to replace it.
struct LockedReplica<'a> {
    incoming: &'a ObjectInfo,
    stored: &'a ObjectInfo,
}

impl LockedReplica<'_> {
    fn locked_error(&self) -> Error {
        ObjectLocked { bucket: self.stored.bucket.clone(), object: self.stored.name.clone(), version_id: self.stored.version_id.clone(), ..Default::default() }.into()
    }

    /// Whether the replica changes the protection (retention, encryption) or the framing of the stored data.
    fn changes_protection(&self) -> bool {
        if stored_object_lock_state(&self.stored.user_defined).compliance_would_weaken(&stored_object_lock_state(&self.incoming.user_defined)) {
            return true;
        }
        let incoming_ssec = crypto::SSEC.is_encrypted(&self.incoming.user_defined);
        if incoming_ssec != crypto::SSEC.is_encrypted(&self.stored.user_defined) {
            return true;
        }
        incoming_ssec && self.ssec_framing_differs()
    }

    // Without the customer key, compare ciphertext and its interpretation.
    // Equal ciphertext with a changed seal or multipart framing is not the
    // same object, even if the supplied ETag and size are unchanged.
    fn ssec_framing_differs(&self) -> bool {
        let (incoming, stored) = (self.incoming, self.stored);
        match (incoming.get_actual_size(), stored.get_actual_size()) {
            (Ok(incoming_size), Ok(stored_size)) if incoming_size == stored_size => {}
            _ => return true,
        }
        let compression_key = format!("{}{}", RESERVED_METADATA_PREFIX, "compression");
        let sealing_keys = [crypto::META_IV, crypto::META_ALGORITHM, crypto::META_SEALED_KEY_SSEC, compression_key.as_str()];
        let differs = |key: &&str| incoming.user_defined.get(*key).cloned().unwrap_or_default() != stored.user_defined.get(*key).cloned().unwrap_or_default();
        if sealing_keys.iter().any(differs) {
            return true;
        }
        let incoming_multipart = crypto::is_multi_part(&incoming.user_defined);
        if incoming_multipart != crypto::is_multi_part(&stored.user_defined) || incoming.is_multipart() != stored.is_multipart() {
            return true;
        }
        incoming_multipart && self.parts_differ()
    }

    fn parts_differ(&self) -> bool {
        let (incoming, stored) = (&self.incoming.parts, &self.stored.parts);
        incoming.len() != stored.len() || incoming.iter().zip(stored).any(|(incoming_part, stored_part)| incoming_part.number != stored_part.number || incoming_part.size != stored_part.size)
    }
}

// verifyLockedReplica compares the actual data, never a sender's ETag or
// checksum assertion. A peer may retransmit a protected version to update its
// metadata, but may not replace its content. Call under the object write lock.
pub async fn verify_locked_replica(ctx: &Ctx, incoming: &ObjectInfo, stored: &ObjectInfo, open_incoming: ReplicaContentOpenFn, open_stored: ReplicaContentOpenFn) -> Result<()> {
    if !enforce_retention_for_deletion(ctx, stored) {
        return Ok(());
    }
    let replica = LockedReplica { incoming, stored };
    if replica.changes_protection() {
        return Err(replica.locked_error());
    }
    let incoming_digest = digest_replica_content(&open_incoming).await?;
    let stored_digest = digest_replica_content(&open_stored).await?;
    if incoming_digest != stored_digest {
        return Err(replica.locked_error());
    }
    Ok(())
}

/// The options that look a protected version up for a replica: no lock, no audit log, the null version by default.
pub fn lookup_options(incoming: &ObjectInfo) -> ObjectOptions {
    let version_id = if incoming.version_id.is_empty() { NULL_VERSION_ID.to_string() } else { incoming.version_id.clone() };
    ObjectOptions { version_id, no_lock: true, no_audit_log: true, replication_request: true, ..Default::default() }
}

impl ErasureObjects {
    pub async fn guard_replica_content(&self, ctx: &Ctx, incoming: IncomingReplica) -> Result<()> {
        let options = lookup_options(&incoming.info);
        let stored = match self.read_object_info(&incoming.bucket, &incoming.object, &options).await {
            Ok(stored) => stored,
            Err(error) if is_err_object_not_found(&error) || is_err_version_not_found(&error) || is_err_method_not_allowed(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        let open_stored = self.open_stored_replica(&incoming, options);
        verify_locked_replica(ctx, &incoming.info, &stored, incoming.open_content, open_stored).await
    }

    fn open_stored_replica(&self, incoming: &IncomingReplica, options: ObjectOptions) -> ReplicaContentOpenFn {
        let (erasure_objects, bucket, object) = (self.clone(), incoming.bucket.clone(), incoming.object.clone());
        Arc::new(move || {
            let (erasure_objects, bucket, object, options) = (erasure_objects.clone(), bucket.clone(), object.clone(), options.clone());
            Box::pin(async move { erasure_objects.get_object_n_info(ObjectRef::new(&bucket, &object), None, &::http::HeaderMap::default(), options).await })
        })
    }
}

/// A replica version staged for commit: its place, the erasure shards that hold it and the options of the write.
pub struct StagedReplica<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
    pub stage_bucket: &'a str,
    pub stage_object: &'a str,
    /// In erasure shard order, as passed to renameData.
    pub metadata: &'a [FileInfo],
    pub disks: &'a [Option<Arc<dyn StorageAPI>>],
    pub options: &'a ObjectOptions,
}

/// The owned state of a staged replica, from which its content is opened any number of times.
struct StagedContent {
    erasure_objects: ErasureObjects,
    bucket: String,
    object: String,
    stage_bucket: String,
    stage_object: String,
    metadata: Vec<FileInfo>,
    disks: Vec<Option<Arc<dyn StorageAPI>>>,
    options: ObjectOptions,
    incoming: ObjectInfo,
    file_info: FileInfo,
}

impl StagedContent {
    fn locked_error(&self) -> Error {
        ObjectLocked { bucket: self.bucket.clone(), object: decode_dir_object(&self.object), version_id: self.incoming.version_id.clone(), ..Default::default() }.into()
    }

    // A replica may assert the source's logical size. A compressed GET
    // limits its output to that size, so verify it against the lengths
    // recorded while consuming the uploaded parts before comparing GETs.
    // Otherwise a forged zero size could hide a non-empty replacement.
    fn check_declared_size(&self) -> Result<()> {
        let actual: i64 = self.incoming.parts.iter().map(|part| part.actual_size).sum();
        match self.incoming.get_actual_size() {
            Ok(declared) if declared == actual => Ok(()),
            _ => Err(self.locked_error()),
        }
    }

    /// The drives and metadata in original drive order: the ordinary reader expects that, not shard order.
    fn drive_order(&self) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<FileInfo>) {
        let mut disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; self.disks.len()];
        let mut metadata: Vec<FileInfo> = vec![FileInfo::default(); self.metadata.len()];
        for (position, shard) in self.file_info.erasure.distribution.iter().enumerate() {
            disks[position] = self.disks[shard - 1].clone();
            metadata[position] = self.metadata[shard - 1].clone();
            metadata[position].erasure.index = *shard as _;
        }
        (disks, metadata)
    }

    async fn open(&self) -> Result<GetObjectReader> {
        // A marker-only peer write does not reconcile the stored protection.
        // It therefore cannot replace a protected version, even with equal data.
        if !self.options.replica_lock_reconcile {
            return Err(self.locked_error());
        }
        if self.incoming.is_compressed() {
            self.check_declared_size()?;
        }
        let read_options = ObjectOptions { no_decryption: crypto::SSEC.is_encrypted(&self.incoming.user_defined), ..Default::default() };
        let (mut wrap_reader, offset, length) = new_get_object_reader(self.erasure_objects.deps.host, None, self.incoming.clone(), &read_options, &::http::HeaderMap::default()).await?;
        let (read_disks, read_metadata) = self.drive_order();
        // the decode runs on a task and ends the pipe with its result (the error reaches the reader)
        let (erasure_objects, stage_bucket, stage_object, file_info) = (self.erasure_objects.clone(), self.stage_bucket.clone(), self.stage_object.clone(), self.file_info.clone());
        let (pipe_reader, pipe) = s3lite_rt::io::spawn_pipe(4, move |pipe_writer| {
            Box::pin(async move {
                erasure_objects.get_object_with_file_info(ObjectRef::new(&stage_bucket, &stage_object), ReadWindow { start_offset: offset, length }, pipe_writer, ObjectSnapshot { file_info: &file_info, meta_arr: read_metadata, online_disks: read_disks }).await.map_err(s3lite_errkit::Shared::into_io)
            })
        });
        let closer = pipe.clone();
        let reader = wrap_reader(Box::new(pipe_reader), &::http::HeaderMap::default(), vec![Box::new(move || closer.close_and_wait())]).await;
        if reader.is_err() {
            pipe.close_and_wait();
        }
        reader
    }
}

impl ErasureObjects {
    /// The guard of a write that carries none: the one this erasure set itself provides.
    fn default_replica_guard(&self) -> ReplicaContentGuardFn {
        let erasure_objects = self.clone();
        Arc::new(move |ctx: Ctx, bucket: String, object: String, info: ObjectInfo, open_content: ReplicaContentOpenFn| {
            let erasure_objects = erasure_objects.clone();
            Box::pin(async move { erasure_objects.guard_replica_content(&ctx, IncomingReplica { bucket, object, info, open_content }).await })
        })
    }

    // checkReplicaContent reads the staged version before rename commits it. Its
    // data is decoded/decrypted just like a GET (raw ciphertext for SSE-C), so this
    // covers multipart, compression and destination SSE-S3/KMS re-encryption.
    pub async fn check_replica_content(&self, staged: &StagedReplica<'_>) -> Result<()> {
        // TODO(port): Go passes ctx; ctx is dropped per PORTING.md, GlobalContext stands in
        let ctx = GLOBAL_CONTEXT.clone();
        let options = staged.options;
        if (!options.replica_lock_reconcile && !options.replication_request) || options.data_movement {
            return Ok(());
        }
        let file_info = staged.disks.iter().zip(staged.metadata).find(|(disk, _)| disk.is_some()).map(|(_, metadata)| metadata.clone()).unwrap_or_default();
        let incoming = file_info.to_object_info(&HostDecrypter(self.deps.host), staged.bucket, staged.object, options.versioned || options.version_suspended);
        let guard = options.replica_content_guard.clone().unwrap_or_else(|| self.default_replica_guard());
        let content = Arc::new(StagedContent {
            erasure_objects: self.clone(),
            bucket: staged.bucket.to_string(),
            object: staged.object.to_string(),
            stage_bucket: staged.stage_bucket.to_string(),
            stage_object: staged.stage_object.to_string(),
            metadata: staged.metadata.to_vec(),
            disks: staged.disks.to_vec(),
            options: options.clone(),
            incoming: incoming.clone(),
            file_info,
        });
        let open_incoming: ReplicaContentOpenFn = Arc::new(move || {
            let content = content.clone();
            Box::pin(async move { content.open().await })
        });
        guard(ctx, staged.bucket.to_string(), staged.object.to_string(), incoming, open_incoming).await
    }
}

pub use s3lite_ports::cmd::engine_vocab::{ReplicaContentGuardFn, ReplicaContentOpenFn};

#[cfg(test)]
mod tests;
