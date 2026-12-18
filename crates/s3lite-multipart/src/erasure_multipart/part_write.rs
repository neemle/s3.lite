use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::internal::{crypto, hash};
use crate::sio;
use crate::erasure_multipart::read_part::part_info_of;
use crate::erasure_multipart::disk_list::DiskList;
use crate::erasure_multipart::part_rename::PartRename;
use crate::erasure_multipart::parts_quorum::publish_lock_path;
use s3lite_time::Timestamp;

/// One upload of a part: the part is erasure coded to a temporary location and then renamed into the upload.
pub struct PartWrite<'a> {
    pub(super) set: &'a ErasureObjects,
    pub(super) part: PartRef<'a>,
    pub(super) options: ObjectOptions,
    pub(super) file_info: FileInfo,
    pub(super) online_disks: DiskList,
    pub(super) write_quorum: isize,
    pub(super) upload_id_path: String,
    pub(super) part_suffix: String,
    pub(super) tmp_part_path: String,
    pub(super) expected_checksum_type: hash::ChecksumType,
    pub(super) checksum_enabled: bool,
}

impl PartWrite<'_> {
pub(super) async fn write(&mut self, reader: &mut PutObjReader) -> Result<PartInfo> {
        let UploadRef { bucket, object, .. } = self.part.upload;
        let size = reader.reader.clone().size();
        let erasure = new_erasure(&GLOBAL_CONTEXT, self.file_info.erasure.data_blocks, self.file_info.erasure.parity_blocks, self.file_info.erasure.block_size)
            .map(|erasure| erasure.with_pool(self.set.deps.byte_pool.clone()))
            .map_err(|err| to_object_err(err, &[bucket, object]))?;

        let mut buffer = self.io_buffer(size);
        let written = self.encode(reader, &erasure, &mut buffer).await?;

        // Rename temporary part file to its final location.
        let part_path = path_join(&[&self.upload_id_path, &self.file_info.data_dir, &self.part_suffix]);
        let mut part_info = self.part_info(reader, written)?;
        part_info.mod_time = self.rename_into_upload(&part_info, &part_path).await?;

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
        buffer.truncate(block_size as usize);
        buffer
    }

/// Returns a pooled buffer to the pool.
    fn recycle_buffer(&self, size: i64, buffer: Vec<u8>) {
        let block_size = self.file_info.erasure.block_size;
        let pool = self.set.deps.byte_pool.clone();
        let was_allocated = (size == 0) | ((size < block_size) & (size != -1)) | ((pool.width() as i64) < block_size);
        if !was_allocated {
            pool.put(buffer);
        }
    }

/// Erasure codes the stream to the temporary location of every online disk; returns the number of bytes written.
    pub(super) async fn encode(&mut self, reader: &PutObjReader, erasure: &Erasure, buffer: &mut Vec<u8>) -> Result<i64> {
        let UploadRef { bucket, object, .. } = self.part.upload;
        let data = reader.reader.clone();
        let (length, shard_size) = (erasure.shard_file_size(data.size())?, erasure.shard_size()?);
        let mut writers: Vec<Option<ShardWriter>> = Vec::with_capacity(self.online_disks.len());
        for disk in &self.online_disks {
            writers.push(disk.as_ref().map(|disk| {
                let io = erasure.shard_io(self.set.deps.engine.drive_max_timeout());
                new_bitrot_writer(disk.clone(), &ShardFileSpec { origvolume: bucket, volume: self.set.sys().tmp(), file_path: &self.tmp_part_path, length, shard_size }, io)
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

        Ok(ObjectPartInfo { number: self.part.part_id as usize, e_tag: md5_hex, size: written, actual_size, index, checksums: part_checksums, ..Default::default() })
    }

/// Renames the temporary part file into the upload, serialized with concurrent uploads of the same part. Returns the time of
/// the publication, which the part records: of two uploads of one part the later one then has the later time.
    async fn rename_into_upload(&mut self, part_info: &ObjectPartInfo, part_path: &str) -> Result<Timestamp> {
        let UploadRef { bucket, object, upload_id } = self.part.upload;

        // Serialize concurrent part uploads.
        let part_lock_path = path_join(&[object, upload_id, &self.part.part_id.to_string()]);
        let part_id_lock = self.set.new_ns_lock(bucket, &part_lock_path);
        let part_lock_context = part_id_lock.get_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await?;

        let published = ObjectPartInfo { mod_time: utc_now(), ..part_info.clone() };
        let renamed = self.rename_under_upload_locks(&published.encode_msg(Vec::new()), part_path).await;
        part_id_lock.unlock_exclusive(part_lock_context);
        renamed.map(|()| published.mod_time)
    }

/// The rename, under the read locks of the upload: the one of the upload ID, and the one a completion holds to keep the
/// parts as they are.
    async fn rename_under_upload_locks(&mut self, part_metadata: &[u8], part_path: &str) -> Result<()> {
        let UploadRef { bucket, object, upload_id } = self.part.upload;
        let upload_lock = self.set.new_ns_lock(bucket, &path_join(&[object, upload_id]));
        let upload_context = upload_lock.get_r_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await?;
        let publish_lock = self.set.new_ns_lock(bucket, &publish_lock_path(object, upload_id));
        let publish_context = match publish_lock.get_r_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await {
            Ok(context) => context,
            Err(err) => {
                upload_lock.r_unlock(upload_context);
                return Err(err);
            }
        };

        let rename = PartRename {
            src_bucket: self.set.sys().tmp(),
            src_entry: &self.tmp_part_path,
            dst_bucket: self.set.sys().multipart(),
            dst_entry: part_path,
            opts_meta: part_metadata,
            write_quorum: self.write_quorum,
            skip_parent: &self.upload_id_path,
        };
        let (online_disks, renamed) = self.set.rename_part(&self.online_disks, &rename).await;
        self.online_disks = online_disks;
        publish_lock.r_unlock(publish_context);
        upload_lock.r_unlock(upload_context);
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

#[cfg(test)]
#[path = "part_write_tests.rs"]
mod tests;
