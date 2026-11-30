//! PORT OF go-src/cmd/bitrot-streaming.go (215 lines)
#![warn(unused_must_use)]
use crate::cmd::bitrot::{ReadAt, ShardIo};
use s3lite_kernel::domain::kernel::miscutil::ceil_frac;
use s3lite_ports::ports::storage::{FileSource, StorageAPI, StoragePath};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{BitrotAlgorithm, BitrotHash, DEFAULT_BITROT_ALGORITHM};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::task::TaskTracker;
use crate::internal::ioutil;
use crate::internal::ringbuffer;

// The ring buffer a drive writer drains: the writer side with its per-write deadline, the ring itself, the task that
// feeds the drive from it and the pooled buffer behind the ring.
struct RingSink {
    writer: ioutil::DeadlineWriter,
    ring: Arc<ringbuffer::RingBuffer>,
    drained: TaskTracker,
    buffer: Vec<u8>,
    pool: Arc<crate::internal::bpool::BytePoolCap>,
}

// A writer that is dropped before it was closed (the encode was cancelled) must not leave the task that feeds the drive
// waiting for bytes that never come: that task would keep a worker thread of the runtime for good.
impl Drop for RingSink {
    fn drop(&mut self) {
        if !self.drained.is_closed() {
            self.ring.close_with_error(Some(ringbuffer::RbErr::Other("the shard writer was dropped before it was closed".to_string())));
        }
    }
}

// Where a shard writer puts its bytes: the ring buffer a drive writer drains (with a per-write deadline), or a shared
// in-memory buffer (inline data).
enum ShardSink {
    Ring(RingSink),
    Memory(Arc<std::sync::Mutex<Vec<u8>>>),
}

impl ShardSink {
    async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        match self {
            ShardSink::Ring(sink) => sink.writer.write_from(bytes).await.map(|_| ()),
            ShardSink::Memory(buffer) => {
                buffer.lock().unwrap().extend_from_slice(bytes);
                Ok(())
            }
        }
    }

    // Tells the drive writer that the stream is broken, so that it does not keep a truncated file.
    fn abort(&self, error: &Error) {
        match self {
            ShardSink::Ring(sink) => sink.ring.close_with_error(Some(ringbuffer::RbErr::Other(error.to_string()))),
            ShardSink::Memory(_) => {}
        }
    }

    async fn close(&mut self) -> Result<()> {
        match self {
            ShardSink::Ring(sink) => {
                // Close the underlying writer.
                // This will also flush the ring buffer.
                let error = sink.writer.close();

                // Wait for all data to be written before returning else it causes race conditions.
                // Race condition is because of io.PipeWriter implementation. i.e consider the following
                // sequent of operations:
                // 1) pipe.Write()
                // 2) pipe.Close()
                // Now pipe.Close() can return before the data is read on the other end of the pipe and written to the disk
                // Hence an immediate Read() on the file can return incorrect data.
                sink.drained.close();
                sink.drained.wait().await;

                // Recycle the buffer (a second close puts back an empty one, which the pool refuses).
                sink.pool.put(std::mem::take(&mut sink.buffer));
                // The drive can fail while syncing or closing the file after it drains the ring.
                error.and_then(|()| sink.writer.close())
            }
            ShardSink::Memory(_) => Ok(()),
        }
    }
}

/// One shard file being written during an erasure encode or heal: every block of `shard_size` bytes is preceded by its
/// bitrot hash in the stream (HighwayHash256S).
pub struct ShardWriter {
    sink: ShardSink,
    hash: BitrotHash,
    shard_size: i64,
    finished: bool,
}

impl ShardWriter {
    /// Writes one block: `shard_size` bytes, or a shorter last one that ends the stream. A failure breaks the stream.
    pub async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let result = self.write_block(bytes).await;
        result.inspect_err(|error| self.sink.abort(error))
    }

    async fn write_block(&mut self, bytes: &[u8]) -> Result<()> {
        self.admit_block(bytes.len())?;
        self.hash.reset();
        let _ = self.hash.write_from(bytes); // hashing never fails
        let sum = self.hash.sum(&[]);
        self.sink.write(&sum).await?;
        self.sink.write(bytes).await
    }

    // Checks that a block of `len` bytes may be written; a block shorter than the shard size is the last one.
    fn admit_block(&mut self, len: usize) -> Result<()> {
        if self.finished {
            return Err(anyhow!("bitrot write not allowed"));
        }
        if len as i64 > self.shard_size {
            return Err(anyhow!("unexpected bitrot buffer size"));
        }
        if (len as i64) < self.shard_size {
            self.finished = true;
        }
        Ok(())
    }

    /// Ends the stream and waits until the drive has taken everything.
    pub async fn close(&mut self) -> Result<()> {
        self.sink.close().await
    }
}

// newStreamingBitrotWriterBuffer returns a shard writer whose output is appended to the supplied shared buffer.
pub fn new_streaming_bitrot_writer_buffer(buffer: Arc<std::sync::Mutex<Vec<u8>>>, shard_size: i64) -> ShardWriter {
    ShardWriter { sink: ShardSink::Memory(buffer), hash: DEFAULT_BITROT_ALGORITHM.new(), shard_size, finished: false }
}

// The size of the shard file: the data plus the bitrot checksums (-1 for compressed objects, whose length is unknown).
fn stream_total_size(length: i64, shard_size: i64, hsize: usize) -> i64 {
    if length == -1 {
        return -1;
    }
    ceil_frac(length, shard_size) * (hsize as i64) + length
}

// Where a shard writer puts its shard file: `length` is the data size (-1 when unknown).
#[derive(Clone, Copy)]
pub struct ShardFileSpec<'a> {
    pub origvolume: &'a str,
    pub volume: &'a str,
    pub file_path: &'a str,
    pub length: i64,
    pub shard_size: i64,
}

// Returns the shard writer of a drive file: the blocks go through a ring buffer to a task that creates the file.
pub fn new_bitrot_writer(disk: Arc<dyn StorageAPI>, file: &ShardFileSpec, io: ShardIo) -> ShardWriter {
    let ShardFileSpec { origvolume, volume, file_path, length, shard_size } = *file;
    let hasher = DEFAULT_BITROT_ALGORITHM.new();
    let ShardIo { drive_timeout, pool } = io;
    let buffer = pool.get_value();
    let ring = ringbuffer::new_buffer(buffer.len());

    let drained = TaskTracker::new();
    let total_file_size = stream_total_size(length, shard_size, hasher.size());
    let drive_ring = ring.clone();
    let origvolume = origvolume.to_string();
    let path = StoragePath::new(volume.to_string(), file_path.to_string());
    drained.spawn(async move {
        let mut source = BitrotRingReader(drive_ring.clone());
        let result = disk.create_file(&Ctx::background(), origvolume, path, FileSource { size: total_file_size, reader: &mut source }).await;
        drive_ring.close_with_error(result.err().map(|error| ringbuffer::RbErr::Other(error.to_string())));
    });
    let writer = ioutil::new_deadline_writer(ring.write_closer(), drive_timeout);
    ShardWriter { sink: ShardSink::Ring(RingSink { writer, ring, drained, buffer, pool }), hash: hasher, shard_size, finished: false }
}

// The open stream of a streaming reader and the shard offset its next block must be read at.
struct OpenStream {
    source: Box<dyn AsyncRead + Send + Unpin>,
    next_offset: i64,
}

// ReadAt() implementation which verifies the bitrot hash available as part of the stream.
pub(crate) struct StreamingBitrotReader {
    disk: Arc<dyn StorageAPI>,
    data: Vec<u8>,
    stream: Option<OpenStream>,
    volume: String,
    file_path: String,
    till_offset: i64,
    hash: BitrotHash,
    shard_size: i64,
}

impl StreamingBitrotReader {
    // For the first ReadAt() call we need to open the stream for reading, at the stream position of shard `offset`:
    // from the inline data when there is some (or nothing is left to read), else from the drive.
    async fn open(&mut self, offset: i64) -> Result<OpenStream> {
        let stream_offset = (offset / self.shard_size) * (self.hash.size() as i64) + offset;
        let source: Box<dyn AsyncRead + Send + Unpin> = if self.data.is_empty() && self.till_offset != stream_offset {
            let path = StoragePath::new(self.volume.to_string(), self.file_path.to_string());
            Box::new(self.disk.read_file_stream(&Ctx::background(), path, stream_offset, self.till_offset - stream_offset).await?)
        } else {
            let mut memory = std::io::Cursor::new(self.data.clone());
            memory.set_position(stream_offset.max(0) as u64);
            Box::new(memory.take((self.till_offset - stream_offset).max(0) as u64))
        };
        Ok(OpenStream { source, next_offset: offset })
    }
}

#[async_trait::async_trait]
impl ReadAt for StreamingBitrotReader {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        if offset % self.shard_size != 0 {
            // Offset should always be aligned to b.shardSize
            // Can never happen unless there are programmer bugs
            return Err(StorageError::Unexpected.into());
        }
        let mut stream = match self.stream.take() {
            Some(stream) => stream,
            None => self.open(offset).await?,
        };
        if offset != stream.next_offset {
            // Can never happen unless there are programmer bugs
            return Err(StorageError::Unexpected.into());
        }
        let mut stored_sum = vec![0u8; self.hash.size()];
        stream.source.read_exact(&mut stored_sum).await?;
        stream.source.read_exact(buffer).await?;
        self.hash.reset();
        let _ = self.hash.write_from(buffer); // hashing never fails
        if self.hash.sum(&[]) != stored_sum {
            return Err(StorageError::FileCorrupt.into());
        }
        stream.next_offset += buffer.len() as i64;
        self.stream = Some(stream);
        Ok(buffer.len())
    }

    // the stream is released by dropping it
    async fn close(&mut self) {
        self.stream = None;
    }
}

// The shard file a bitrot reader reads: `tillOffset` is the end of the data wanted, without the bitrot checksums.
#[derive(Clone, Copy)]
pub struct ShardReadSpec<'a> {
    pub volume: &'a str,
    pub file_path: &'a str,
    pub till_offset: i64,
    pub algo: BitrotAlgorithm,
    pub shard_size: i64,
}

// Returns streaming bitrot reader implementation.
pub(crate) fn new_streaming_bitrot_reader(disk: Arc<dyn StorageAPI>, data: Vec<u8>, file: &ShardReadSpec) -> StreamingBitrotReader {
    let ShardReadSpec { volume, file_path, till_offset, algo, shard_size } = *file;
    let hash = algo.new();
    StreamingBitrotReader {
        disk,
        data,
        stream: None,
        volume: volume.to_string(),
        file_path: file_path.to_string(),
        till_offset: ceil_frac(till_offset, shard_size) * (hash.size() as i64) + till_offset,
        hash,
        shard_size,
    }
}

// bitrotRingReader is the read side of a ring buffer as a tokio AsyncRead.
// TODO(port): RingBuffer.Read blocks on a condvar; it is driven with block_in_place.
pub(crate) struct BitrotRingReader(pub Arc<ringbuffer::RingBuffer>);

impl tokio::io::AsyncRead for BitrotRingReader {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let rb = this.0.clone();
        let destination = buffer.initialize_unfilled();
        let (n, err) = s3lite_rt::blocking(|| rb.read_into(destination));
        if n > 0 {
            buffer.advance(n);
            return std::task::Poll::Ready(Ok(()));
        }
        match err {
            None | Some(ringbuffer::RbErr::EOF) => std::task::Poll::Ready(Ok(())),
            Some(error) => std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::Other, error))),
        }
    }
}

#[cfg(test)]
mod tests;
