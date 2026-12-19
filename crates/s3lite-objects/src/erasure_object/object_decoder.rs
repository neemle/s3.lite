use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::prelude::Arc;
use s3lite_time::Timestamp;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure_object::object_snapshot::ObjectSnapshot;

// Decodes the parts of one object from its disks.
pub(super) struct ObjectDecoder<'a> {
    pub(super) objects: &'a ErasureObjects,
    pub(super) object: ObjectRef<'a>,
    pub(super) file_info: &'a FileInfo,
    pub(super) online_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) meta_arr: Vec<FileInfo>,
    pub(super) erasure: Erasure,
    pub(super) heal_once: std::sync::Once,
}

impl<'a> ObjectDecoder<'a> {
pub(super) fn new(objects: &'a ErasureObjects, object: ObjectRef<'a>, snapshot: ObjectSnapshot<'a>) -> Result<Self> {
        // Reorder online disks and parts metadata based on erasure distribution order.
        let (online_disks, meta_arr) = shuffle_disks_and_parts_metadata_by_index(&snapshot.online_disks, &snapshot.meta_arr, snapshot.file_info);
        let erasure = objects.pooled_erasure(snapshot.file_info).map_err(|error| to_object_err(error, &[object.bucket, object.object]))?;
        Ok(ObjectDecoder { objects, object, file_info: snapshot.file_info, online_disks, meta_arr, erasure, heal_once: std::sync::Once::new() })
    }

pub(super) async fn decode(&self, first: (usize, i64), last_part_index: usize, length: i64, writer: &mut (dyn tokio::io::AsyncWrite + Send + Unpin)) -> Result<()> {
        let (mut part_index, mut part_offset) = first;
        let mut total_bytes_read: i64 = 0;
        while part_index <= last_part_index && total_bytes_read != length {
            total_bytes_read += self.decode_part(part_index, part_offset, length - total_bytes_read, writer).await?;
            // partOffset will be valid only for the first part, hence reset it to 0 for
            // the remaining parts.
            part_offset = 0;
            part_index += 1;
        }
        Ok(())
    }

// Decodes one part into the writer; returns the number of bytes written.
    async fn decode_part(&self, part_index: usize, part_offset: i64, remaining: i64, writer: &mut (dyn tokio::io::AsyncWrite + Send + Unpin)) -> Result<i64> {
        let part_size = self.file_info.parts[part_index].size;
        // partLength should be adjusted so that we don't write more data than what was requested.
        let part_length = (part_size - part_offset).min(remaining);
        let till_offset = self.erasure.shard_file_offset(part_offset, part_length, part_size)?;
        let (readers, prefer) = self.bitrot_readers(part_index, till_offset)?;
        let (written, decode_error) = self.erasure.decode_value(&GLOBAL_CONTEXT, writer, readers.clone(), &DecodeRequest { range: DecodeRange { offset: part_offset, length: part_length }, plan: ReadPlan { total_length: part_size, prefer: &prefer } }).await;
        // Note: we should not be defer'ing the following closeBitrotReaders() call as
        // we are inside a for loop i.e if we use defer, we would accumulate a lot of open files by the time
        // we return from this function.
        for reader in readers.iter().flatten() {
            reader.lock().await.close().await;
        }
        self.settle_decode_error(decode_error, written == part_length)?;
        Ok(part_length)
    }

// The bitrot readers of a part, one per disk, and whether to prefer them (local disks).
    fn bitrot_readers(&self, part_index: usize, till_offset: i64) -> Result<(Vec<Option<ReaderAtShared>>, Vec<bool>)> {
        let part_number = self.file_info.parts[part_index].number;
        let shard_size = self.erasure.shard_size()?;
        Ok((0..self.online_disks.len())
            .map(|index| match self.bitrot_reader(index, part_number, till_offset, shard_size) {
                Some((reader, local)) => (Some(reader), local),
                None => (None, false),
            })
            .unzip())
    }

fn bitrot_reader(&self, index: usize, part_number: usize, till_offset: i64, shard_size: i64) -> Option<(ReaderAtShared, bool)> {
        let disk = self.online_disks[index].as_ref()?; // disk == OfflineDisk
        let meta = &self.meta_arr[index];
        if !meta.is_valid() || !meta.erasure.equal(&self.file_info.erasure) {
            return None;
        }
        // Get the checksums of the current part.
        let checksum_info = meta.erasure.get_checksum_info(part_number as i64);
        let part_path = path_join(&[self.object.object, &meta.data_dir, &format!("part.{part_number}")]);
        let reader = new_bitrot_reader(disk.clone(), meta.data.clone().unwrap_or_default(), &ShardReadSpec { volume: self.object.bucket, file_path: &part_path, till_offset, algo: checksum_info.algorithm, shard_size }, checksum_info.hash);
        Some((Arc::new(tokio::sync::Mutex::new(reader)), disk.hostname() == ""))
    }

// A decode error after all the requested bytes were written means that some parts or data
    // blocks are missing or corrupted: attempt a heal to successfully heal them for future calls
    // and proceed instead of throwing errors.
    fn settle_decode_error(&self, decode_error: Option<Error>, all_written: bool) -> Result<()> {
        let Some(error) = decode_error else {
            return Ok(());
        };
        if all_written {
            self.queue_heal(&error);
            return Ok(());
        }
        Err(to_object_err(error, &[self.object.bucket, self.object.object]))
    }

// Queues a partial heal for a missing or corrupt part; false for other errors.
    pub(super) fn queue_heal(&self, error: &Error) -> bool {
        let corrupt = s3lite_errkit::has(error, &StorageError::FileCorrupt);
        if !corrupt && !s3lite_errkit::has(error, &StorageError::FileNotFound) {
            return false;
        }
        self.heal_once.call_once(|| {
            self.objects.deps.heal.add_partial_op(PartialOperation {
                bucket: self.object.bucket.to_string(),
                object: self.object.object.to_string(),
                version_id: self.file_info.version_id.clone(),
                queued: Timestamp::now(),
                set_index: self.objects.set_index as isize,
                pool_index: self.objects.pool_index as isize,
                bitrot_scan: corrupt,
                ..Default::default()
            });
        });
        true
    }
}
