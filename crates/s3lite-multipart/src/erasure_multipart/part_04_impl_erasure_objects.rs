use s3lite_kernel::domain::kernel::pathjoin::path_join;
use anyhow::{Result, anyhow};
use crate::erasure_multipart::part_01_io_writer::ErasureObjectsErasureMultipart2;
use crate::erasure_multipart::part_03_impl_erasure_objects::{ErasureObjectsErasureMultipart4, PartRename};
use crate::erasure_multipart::part_05_impl_erasure_objects::part_info_of;
use s3lite_erasure::cmd::{
    EncodeSink, Erasure, OBJECT_OP_IGNORED_ERRS, ShardFileSpec, ShardWriter, close_bitrot_writers,
    new_bitrot_writer, new_erasure, reduce_read_quorum_errs, reduce_write_quorum_errs,
    shuffle_disks,
};
use s3lite_erasure::env::EngineHost;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_metacache::host::MetacacheHost;
use s3lite_objects::erasure;
use s3lite_objects::erasure::ErasureObjects;
use s3lite_objects::erasure_audit::audit_object_erasure_set;
use s3lite_objects::erasure_object::{HashReaderSrc, count_online_disks};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{ObjectLayer, PartRef, UploadRef};
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries, Type, clone_mss, multipart_checksum_type,
};
use s3lite_service_core::cmd::hub_ports::{
    LifecycleSysHandle, NotificationRules, PoolsMaintenance, RemoteTargetAdministration,
    ReplicationStatsReports,
};
use s3lite_types::cmd::{FileInfo, HTTPRangeSpecMethods, MultipartInfo, ObjectPartInfo, PartInfo, to_object_err};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::{PeerError, RequestError};
use s3lite_types::prelude::Error;
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_types::reloc::readers::PutObjReader;
use s3lite_xl_storage::cmd::{disk, rename};
use s3lite_xl_storage::cmd::xl_storage::BIG_FILE_THRESHOLD;
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_xl_storage::support::bug_log_if;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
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
use crate::internal::crypto;
use crate::internal::hash;
use crate::internal::logger;
use crate::pkg::sync::errgroup;
use crate::sio;

pub type DiskList = Vec<Option<Arc<dyn StorageAPI>>>;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart5 {
    /// Validate input data size and it can never be less than zero.
    fn check_reader_size(reader: &PutObjReader) -> Result<()>;
    // PutObjectPart - reads incoming stream and internally erasure codes
    // them. This call is similar to single put operation but it is part
    // of the multipart transaction.
    //
    // Implements S3 compatible Upload Part API.
    async fn put_object_part(&self, part: PartRef<'_>, reader: &mut PutObjReader, options: ObjectOptions) -> Result<PartInfo>;
    /// The checksum type of the upload and whether the parts carry one; the part must carry the checksum type of the upload.
    fn check_part_checksum_type(upload: UploadRef<'_>, file_info: &FileInfo, reader: &PutObjReader) -> Result<(hash::ChecksumType, bool)>;
    // GetMultipartInfo returns multipart metadata uploaded during newMultipartUpload, used
    // by callers to verify object states
    // - encrypted
    // - compressed
    // Does not contain currently uploaded parts by design.
    async fn get_multipart_info(&self, bucket: &str, object: &str, upload_id: &str, options: ObjectOptions) -> Result<MultipartInfo>;
    async fn list_parts(&self, online_disks: &[Option<Arc<dyn StorageAPI>>], part_path: &str, read_quorum: isize) -> Result<Vec<i32>>;
    async fn list_part_dir(disk: Option<Arc<dyn StorageAPI>>, sys: SysDirs, part_path: String) -> Result<Vec<String>>;
    /// The file names each drive lists under the part path.
    async fn list_part_files(&self, online_disks: &[Option<Arc<dyn StorageAPI>>], part_path: &str, read_quorum: isize) -> Result<Vec<Vec<String>>>;
}

impl ErasureObjectsErasureMultipart5 for ErasureObjects {

    /// Validate input data size and it can never be less than zero.
    fn check_reader_size(reader: &PutObjReader) -> Result<()> {
        if reader.reader.clone().size() < -1 {
            bug_log_if(&GLOBAL_CONTEXT, anyhow::Error::new(RequestError::InvalidArgument), &[logger::ERROR_KIND]);
            return Err(to_object_err(anyhow::Error::new(RequestError::InvalidArgument), &[]));
        }
        Ok(())
    }

    // PutObjectPart - reads incoming stream and internally erasure codes
    // them. This call is similar to single put operation but it is part
    // of the multipart transaction.
    //
    // Implements S3 compatible Upload Part API.
    async fn put_object_part(&self, part: PartRef<'_>, reader: &mut PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        let PartRef { upload, part_id } = part;
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "PutObjectPart", upload.object, self);
        }

        Self::check_reader_size(reader)?;

        // Validates if upload ID exists.
        let (file_info, _) = self.existing_upload(upload, true).await?;
        let write_quorum = file_info.write_quorum(self.default_w_quorum() as isize);
        let (expected_checksum_type, checksum_enabled) = Self::check_part_checksum_type(upload, &file_info, reader)?;

        // Need a unique name for the part being written in sysMetaBucket to
        // accommodate concurrent PutObjectPart requests
        let part_suffix = format!("part.{part_id}");
        // Random UUID and timestamp for temporary part file.
        let tmp_part = format!("{}x{}", must_get_uuid(), self.deps.clock.now().timestamp_nanos_opt().unwrap_or_default());
        let mut part_write = PartWrite {
            set: self,
            part,
            upload_id_path: self.get_upload_id_dir(upload.bucket, upload.object, upload.upload_id),
            online_disks: shuffle_disks(&self.get_disks(), &file_info.erasure.distribution),
            tmp_part_path: path_join(&[&tmp_part, &part_suffix]),
            part_suffix,
            file_info,
            write_quorum,
            expected_checksum_type,
            checksum_enabled,
            options,
        };

        // Delete the temporary object part. If PutObjectPart succeeds there would be nothing to delete.
        let written = part_write.write(reader).await;
        if count_online_disks(&part_write.online_disks) != part_write.online_disks.len() {
            self.delete_all(self.sys().tmp(), &tmp_part).await;
        }
        written
    }

    /// The checksum type of the upload and whether the parts carry one; the part must carry the checksum type of the upload.
    fn check_part_checksum_type(upload: UploadRef<'_>, file_info: &FileInfo, reader: &PutObjReader) -> Result<(hash::ChecksumType, bool)> {
        let (expected_checksum_type, checksum_enabled) = multipart_checksum_type(&file_info.metadata);
        if checksum_enabled {
            let got = reader.content_checksum_type();
            if !expected_checksum_type.is_set() || !got.is_set() || got.base() != expected_checksum_type {
                let missing = anyhow!("checksum missing, want {:?}, got {:?}", file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default(), got.string());
                return Err(InvalidArgument { bucket: upload.bucket.to_string(), object: file_info.name.clone(), err: Some(missing.into()), ..Default::default() }.into());
            }
        }
        Ok((expected_checksum_type, checksum_enabled))
    }

    // GetMultipartInfo returns multipart metadata uploaded during newMultipartUpload, used
    // by callers to verify object states
    // - encrypted
    // - compressed
    // Does not contain currently uploaded parts by design.
    async fn get_multipart_info(&self, bucket: &str, object: &str, upload_id: &str, options: ObjectOptions) -> Result<MultipartInfo> {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "GetMultipartInfo", object, self);
        }

        let (file_info, _) = self.existing_upload(UploadRef::new(bucket, object, upload_id), false).await?;

        Ok(MultipartInfo {
            bucket: bucket.to_string(),
            object: object.to_string(),
            upload_id: upload_id.to_string(),
            user_defined: clone_mss(&file_info.metadata),
            ..Default::default()
        })
    }

    async fn list_parts(&self, online_disks: &[Option<Arc<dyn StorageAPI>>], part_path: &str, read_quorum: isize) -> Result<Vec<i32>> {
        let listings = self.list_part_files(online_disks, part_path, read_quorum).await?;

        let mut part_quorum_map: HashMap<i32, i32> = HashMap::new();
        for drive_parts in &listings {
            // part files can be either part.N or part.N.meta
            let mut file_counts: HashMap<i32, i32> = HashMap::with_capacity(drive_parts.len());
            for part_num in drive_parts.iter().filter_map(|name| scan_part_number(name)) {
                *file_counts.entry(part_num).or_insert(0) += 1;
            }
            // Include only part.N.meta files with corresponding part.N
            for (part_num, _) in file_counts.into_iter().filter(|(_, count)| *count >= 2) {
                *part_quorum_map.entry(part_num).or_insert(0) += 1;
            }
        }

        let mut part_nums: Vec<i32> = part_quorum_map.into_iter().filter(|(_, count)| (*count as isize) >= read_quorum).map(|(part_num, _)| part_num).collect();
        part_nums.sort();
        Ok(part_nums)
    }

    async fn list_part_dir(disk: Option<Arc<dyn StorageAPI>>, sys: SysDirs, part_path: String) -> Result<Vec<String>> {
        let Some(disk) = disk else {
            return Err(anyhow::Error::new(StorageError::DiskNotFound));
        };
        disk.list_dir(&GLOBAL_CONTEXT, sys.multipart().to_string(), StoragePath::new(sys.multipart().to_string(), part_path), -1).await
    }

    /// The file names each drive lists under the part path.
    async fn list_part_files(&self, online_disks: &[Option<Arc<dyn StorageAPI>>], part_path: &str, read_quorum: isize) -> Result<Vec<Vec<String>>> {
        let group = errgroup::with_n_errs(online_disks.len());

        let listings: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(vec![Vec::new(); online_disks.len()]));
        // List uploaded parts from drives.
        let sys = self.sys().clone();
        for (index, disk) in online_disks.iter().enumerate() {
            let listing = Self::list_part_dir(disk.clone(), sys.clone(), part_path.to_string());
            let listings = listings.clone();
            group.go(
                async move {
                    listings.lock().unwrap()[index] = listing.await?;
                    Ok(())
                },
                index,
            );
        }

        if let Some(err) = reduce_read_quorum_errs(&GLOBAL_CONTEXT, &mut group.wait().await, &OBJECT_OP_IGNORED_ERRS, read_quorum as i64) {
            return Err(err);
        }

        let listings = listings.lock().unwrap().clone();
        Ok(listings)
    }
}

/// Go's `fmt.Sscanf(name, "part.%d", &number)`: the "part." prefix and a leading integer.
fn scan_part_number(name: &str) -> Option<i32> {
    let rest = name.strip_prefix("part.")?;
    let digits_end = rest
        .char_indices()
        .take_while(|(index, ch)| ch.is_ascii_digit() || (*index == 0 && (*ch == '+' || *ch == '-')))
        .last()
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    rest[..digits_end].parse::<i32>().ok()
}

/// One upload of a part: the part is erasure coded to a temporary location and then renamed into the upload.
pub struct PartWrite<'a> {
    set: &'a ErasureObjects,
    part: PartRef<'a>,
    options: ObjectOptions,
    file_info: FileInfo,
    online_disks: DiskList,
    write_quorum: isize,
    upload_id_path: String,
    part_suffix: String,
    tmp_part_path: String,
    expected_checksum_type: hash::ChecksumType,
    checksum_enabled: bool,
}

impl PartWrite<'_> {
    async fn write(&mut self, reader: &mut PutObjReader) -> Result<PartInfo> {
        let UploadRef { bucket, object, .. } = self.part.upload;
        let size = reader.reader.clone().size();
        let erasure = new_erasure(&GLOBAL_CONTEXT, self.file_info.erasure.data_blocks, self.file_info.erasure.parity_blocks, self.file_info.erasure.block_size)
            .map(|erasure| erasure.with_pool(self.set.deps.byte_pool.clone()))
            .map_err(|err| to_object_err(err, &[bucket, object]))?;

        let mut buffer = self.io_buffer(size);
        let written = self.encode(reader, &erasure, &mut buffer).await?;

        // Rename temporary part file to its final location.
        let part_path = path_join(&[&self.upload_id_path, &self.file_info.data_dir, &self.part_suffix]);
        let part_info = self.part_info(reader, written)?;
        self.rename_into_upload(&part_info, &part_path).await?;

        self.recycle_buffer(size, buffer);
        Ok(part_info_of(&part_info))
    }

    /// The buffer for I/O: from the pool if it fits, else a new one.
    fn io_buffer(&self, size: i64) -> Vec<u8> {
        let block_size = self.file_info.erasure.block_size;
        let pool = self.set.deps.byte_pool.clone();
        let mut buffer = if size == 0 {
            vec![0u8; 1] // Allocate at least a byte to reach EOF
        } else if size >= block_size || size == -1 {
            if (pool.width() as i64) < block_size { vec![0u8; block_size as usize] } else { pool.get_value() }
        } else {
            // No need to allocate fully the block size buffer if the incoming data is smaller.
            vec![0u8; size as usize]
        };
        if buffer.len() > block_size as usize {
            buffer.truncate(block_size as usize);
        }
        buffer
    }

    /// Returns a pooled buffer to the pool.
    fn recycle_buffer(&self, size: i64, buffer: Vec<u8>) {
        let block_size = self.file_info.erasure.block_size;
        let pool = self.set.deps.byte_pool.clone();
        let was_allocated = size == 0 || (size < block_size && size != -1) || (pool.width() as i64) < block_size;
        if !was_allocated {
            pool.put(buffer);
        }
    }

    /// Erasure codes the stream to the temporary location of every online disk; returns the number of bytes written.
    async fn encode(&mut self, reader: &PutObjReader, erasure: &Erasure, buffer: &mut Vec<u8>) -> Result<i64> {
        let UploadRef { bucket, object, .. } = self.part.upload;
        let data = reader.reader.clone();
        let mut writers: Vec<Option<ShardWriter>> = Vec::with_capacity(self.online_disks.len());
        for disk in &self.online_disks {
            writers.push(disk.as_ref().map(|disk| {
                let io = erasure.shard_io(self.set.deps.engine.drive_max_timeout());
                new_bitrot_writer(disk.clone(), &ShardFileSpec { origvolume: bucket, volume: self.set.sys().tmp(), file_path: &self.tmp_part_path, length: erasure.shard_file_size(data.size()), shard_size: erasure.shard_size() }, io)
            }));
        }

        let mut to_encode: Box<dyn tokio::io::AsyncRead + Send + Unpin> = Box::new(s3lite_rt::io::BlockingRead(HashReaderSrc(data.clone().unwrap())));
        if data.size() > BIG_FILE_THRESHOLD {
            // Add input readahead.
            // We use 2 buffers, so we always have a full buffer of input.
            to_encode = Box::new(s3lite_rt::io::ReadAhead::spawn_blocking(HashReaderSrc(data.clone().unwrap()), 2, self.file_info.erasure.block_size as usize));
        }

        let encoded = erasure.encode_value(&GLOBAL_CONTEXT, &mut *to_encode, EncodeSink { writers: &mut writers, quorum: self.write_quorum as i64 }, buffer).await;
        let mut close_errs = close_bitrot_writers(&mut writers).await;
        let written = encoded.map_err(|err| to_object_err(err, &[bucket, object]))?;
        if let Some(close_err) = reduce_write_quorum_errs(&GLOBAL_CONTEXT, &mut close_errs, &OBJECT_OP_IGNORED_ERRS, self.write_quorum as i64) {
            return Err(to_object_err(close_err, &[bucket, object]));
        }

        // Should return IncompleteBody{} error when reader has fewer bytes
        // than specified in request header.
        if written < data.size() {
            return Err(IncompleteBody { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into());
        }

        for (disk, writer) in self.online_disks.iter_mut().zip(&writers) {
            if writer.is_none() {
                *disk = None;
            }
        }
        Ok(written)
    }

    /// The stored info of the part that was written.
    fn part_info(&self, reader: &mut PutObjReader, written: i64) -> Result<ObjectPartInfo> {
        let UploadRef { bucket, object, upload_id } = self.part.upload;
        let mut md5_hex = reader.md5_current_hex_string();
        if !self.options.preserve_e_tag.is_empty() {
            md5_hex = self.options.preserve_e_tag.clone();
        }

        let index = self.options.index_cb.as_ref().map_or_else(Vec::new, |index_cb| index_cb());

        let mut actual_size = reader.reader.clone().actual_size();
        let (_, encrypted) = crypto::is_encrypted(&self.file_info.metadata);
        if self.file_info.is_compressed() {
            // ... nothing changes for compressed stream.
            // if actualSize is -1 we have no known way to
            // determine what is the actualSize.
        } else if encrypted {
            // The uploaded length of an encrypted part is always derivable from the
            // bytes just written, and the caller's value cannot be trusted: trusted
            // SSE-C replication and the data movement paths hand over the ciphertext
            // length. Derive it with the arithmetic the read path applies to
            // part.Size, so the stored value matches how the part is read back.
            let Ok(decrypted_size) = sio::decrypted_size(written as u64) else {
                return Err(to_object_err(anyhow::Error::new(TamperError::ObjectTampered), &[bucket, object, upload_id]));
            };
            actual_size = decrypted_size as i64;
        } else if actual_size < 0 {
            actual_size = written;
        }

        let part_checksums = reader.content_checksum();
        if self.checksum_enabled && part_checksums.as_ref().and_then(|checksums| checksums.get(&self.expected_checksum_type.string())).cloned().unwrap_or_default().is_empty() {
            let err = anyhow!("internal error: checksum missing after reading part, want {:?}", self.expected_checksum_type.string());
            bug_log_if(&GLOBAL_CONTEXT, &err, &[]);
            return Err(to_object_err(err, &[bucket, object, upload_id]));
        }

        Ok(ObjectPartInfo { number: self.part.part_id as usize, e_tag: md5_hex, size: written, actual_size, mod_time: utc_now(), index, checksums: part_checksums, ..Default::default() })
    }

    /// Renames the temporary part file into the upload, serialized with concurrent uploads of the same part.
    async fn rename_into_upload(&mut self, part_info: &ObjectPartInfo, part_path: &str) -> Result<()> {
        let UploadRef { bucket, object, upload_id } = self.part.upload;
        let part_metadata = part_info.marshal_msg(Vec::new()).map_err(|err| to_object_err(anyhow!("{err}"), &[self.set.sys().multipart(), part_path]))?;

        // Serialize concurrent part uploads.
        let part_id_lock = self.set.new_ns_lock(bucket, &path_join(&[object, upload_id, &self.part.part_id.to_string()]));
        let part_lock_context = part_id_lock.get_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await?;

        // Read lock for upload id, only held while reading the upload metadata.
        let upload_read_lock = self.set.new_ns_lock(bucket, &path_join(&[object, upload_id]));
        let read_lock_context = match upload_read_lock.get_r_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await {
            Ok(context) => context,
            Err(err) => {
                part_id_lock.unlock_exclusive(part_lock_context);
                return Err(err);
            }
        };

        let rename = PartRename {
            src_bucket: self.set.sys().tmp(),
            src_entry: &self.tmp_part_path,
            dst_bucket: self.set.sys().multipart(),
            dst_entry: part_path,
            opts_meta: &part_metadata,
            write_quorum: self.write_quorum,
            skip_parent: &self.upload_id_path,
        };
        let (online_disks, renamed) = self.set.rename_part(&self.online_disks, &rename).await;
        self.online_disks = online_disks;
        upload_read_lock.r_unlock(read_lock_context);
        part_id_lock.unlock_exclusive(part_lock_context);
        renamed.map_err(|err| self.rename_error(err, part_path))
    }

    fn rename_error(&self, err: Error, part_path: &str) -> Error {
        let UploadRef { bucket, object, upload_id } = self.part.upload;
        if s3lite_errkit::has(&err, &PeerError::UploadIDNotFound) {
            return to_object_err(anyhow::Error::new(PeerError::UploadIDNotFound), &[bucket, object, upload_id]);
        }
        if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
            // An in-quorum StorageError::FileNotFound means that client stream
            // prematurely closed and we do not find any xl.meta or
            // part.1's - in such a scenario we must return as if client
            // disconnected. This means that erasure.Encode() CreateFile()
            // did not do anything.
            return IncompleteBody { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into();
        }
        to_object_err(err, &[self.set.sys().multipart(), part_path])
    }
}
