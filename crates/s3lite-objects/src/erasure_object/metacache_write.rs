use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::prelude::Arc;
use crate::prelude::Mutex;
use s3lite_ctx::Ctx;
use crate::erasure_object::info_version::g14_ignored_targets;
use crate::erasure_object::disk_slots::DiskSlots;
use crate::erasure_object::inline_encoding::InlineEncoding;
use crate::erasure_object::pooled_buffer::PooledBuffer;

// Writes one metacache object, inlined into xl.meta on every disk.
pub(super) struct MetacacheWrite<'a> {
    pub(super) objects: &'a ErasureObjects,
    pub(super) key: &'a str,
    pub(super) erasure: Erasure,
    pub(super) block_size: i64,
    pub(super) write_quorum: i64,
}

impl MetacacheWrite<'_> {
pub(super) fn error(&self, error: Error) -> Error {
        to_object_err(error, &[self.objects.sys().meta(), self.key])
    }

// Fetch buffer for I/O, returns from the pool if not allocates a new one and returns.
    fn io_buffer(&self, size: i64) -> PooledBuffer {
        let block_size = self.block_size;
        let pool = self.objects.deps.byte_pool.clone();
        let mut buffer: PooledBuffer = if size == 0 {
            scopeguard::guard(vec![0u8; 1], Box::new(|_| {})) // Allocate at least a byte to reach EOF
        } else if size >= block_size {
            scopeguard::guard(pool.get_value(), Box::new(move |buffer| pool.put(buffer))) // defer Put(buffer)
        } else {
            // No need to allocate fully blockSizeV1 buffer if the incoming data is smaller.
            scopeguard::guard(vec![0u8; size as usize], Box::new(|_| {}))
        };
        buffer.truncate(block_size as usize);
        buffer
    }

// Erasure codes the data of the reader into one in-memory shard per online disk.
    pub(super) async fn encode(&self, ctx: &Ctx, reader: &mut PutObjReader, online_disks: &DiskSlots) -> Result<InlineEncoding> {
        let data = &mut reader.reader;
        let (shard_file_size, shard_size) = (self.erasure.shard_file_size(data.size())?, self.erasure.shard_size()?);
        let capacity = shard_file_size as usize + 64;
        let shards: Vec<Option<Arc<Mutex<Vec<u8>>>>> = online_disks.iter().map(|disk| disk.as_ref().filter(|disk| disk.is_online()).map(|_| Arc::new(Mutex::new(Vec::with_capacity(capacity))))).collect();
        let mut writers: Vec<Option<ShardWriter>> = shards.iter().map(|shard| shard.as_ref().map(|shard| new_streaming_bitrot_writer_buffer(shard.clone(), shard_size))).collect();

        let mut buffer = self.io_buffer(data.size());
        let mut to_encode = data.clone_reader();
        let encoded = self.erasure.encode_value(ctx, &mut to_encode, EncodeSink { writers: &mut writers, quorum: self.write_quorum }, &mut buffer).await;
        let size = encoded.map_err(|error| self.error(error))?;
        let mut close_errs = close_bitrot_writers(&mut writers).await;
        // The shards of an inline put are in-memory buffers, so the only close failures are
        // DiskNotFound for the slots of offline drives; encode_value answered Ok only with
        // write_quorum writers, which is more than half the set, so those slots are outvoted.
        // The reduce answers Some only when the write was cancelled after its last block.
        if let Some(close_error) = reduce_write_quorum_errs(ctx, &mut close_errs, &g14_ignored_targets(), self.write_quorum) {
            return Err(self.error(close_error));
        }
        // Should return IncompleteBody{} error when reader has fewer bytes
        // than specified in request header.
        if size < data.size() {
            return Err(IncompleteBody { bucket: self.objects.sys().meta().to_string(), object: self.key.to_string(), ..Default::default() }.into());
        }
        let completed = writers.iter().zip(&shards).map(|(writer, shard)| shard.as_ref().filter(|_| writer.is_some()).map(|shard| shard.lock().unwrap().clone()));
        Ok(InlineEncoding { size, shards: completed.collect() })
    }

// Writes the unique `xl.meta` of each disk; the object info is the same in all disks,
    // so it is taken from the first online one (or from the template when none is).
    pub(super) async fn commit(&self, online_disks: &DiskSlots, parts_metadata: &[FileInfo], template: FileInfo, options: &ObjectOptions) -> Result<ObjectInfo> {
        let first_online = online_disks.iter().position(|disk| disk.as_ref().is_some_and(|disk| disk.is_online()));
        let file_info = first_online.map_or(template, |first| parts_metadata[first].clone());
        let meta = self.objects.sys().meta();
        if let (_, Some(error)) = write_unique_file_info(&GLOBAL_CONTEXT, online_disks, MetaTarget { origbucket: "", bucket: meta, prefix: self.key, quorum: self.write_quorum }, parts_metadata).await {
            return Err(self.error(error));
        }
        Ok(file_info.to_object_info(&HostDecrypter(self.objects.deps.host), meta, self.key, options.versioned || options.version_suspended))
    }
}
