//! PORT OF go-src/cmd/bitrot-streaming.go (215 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::task::TaskTracker;
use crate::internal::ioutil;
use crate::internal::ringbuffer;

// Where a streaming bitrot writer puts its bytes: the ring buffer a drive writer drains (with a per-write deadline),
// or a shared in-memory buffer (inline data).
pub(crate) enum ShardSink {
    Ring(ioutil::DeadlineWriter),
    Memory(Arc<std::sync::Mutex<Vec<u8>>>),
}

impl ShardSink {
    async fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        match self {
            ShardSink::Ring(w) => w.write_from(bytes).await,
            ShardSink::Memory(buffer) => {
                buffer.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
        }
    }

    async fn close(&mut self) -> Result<()> {
        match self {
            ShardSink::Ring(w) => w.close(),
            ShardSink::Memory(_) => Ok(()),
        }
    }
}

// Calculates bitrot in chunks and writes the hash into the stream.
pub struct StreamingBitrotWriter {
    pub(crate) iow: ShardSink,
    pub close_with_err: Box<dyn Fn(&Error) + Send + Sync>,
    pub hash: BitrotHash,
    pub shard_size: i64,
    pub can_close: Option<TaskTracker>,
    pub byte_buf: Option<Vec<u8>>,
    // The pool `byteBuf` came from and goes back to on Close.
    pub pool: Option<Arc<crate::internal::bpool::BytePoolCap>>,
    pub finished: bool,
}

impl StreamingBitrotWriter {
    pub async fn write_from(&mut self, bytes: &[u8]) -> Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        self.admit_block(bytes.len())?;
        self.hash.reset();
        let _ = self.hash.write_from(bytes); // Go ignores the returned error
        let hash_bytes = self.hash.sum(&[]);
        let res = self.write_hashed(&hash_bytes, bytes).await;
        res.inspect_err(|error| (self.close_with_err)(error))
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

    // Writes the hash and then the block to the sink.
    async fn write_hashed(&mut self, hash_bytes: &[u8], bytes: &[u8]) -> Result<usize> {
        self.iow.write(hash_bytes).await?;
        let n = self.iow.write(bytes).await?;
        if n != bytes.len() {
            return Err(anyhow::Error::new(s3lite_errkit::short_write()));
        }
        Ok(n)
    }

    pub async fn close(&mut self) -> Result<()> {
        // Close the underlying writer.
        // This will also flush the ring buffer if used.
        let error = self.iow.close().await;

        // Wait for all data to be written before returning else it causes race conditions.
        // Race condition is because of io.PipeWriter implementation. i.e consider the following
        // sequent of operations:
        // 1) pipe.Write()
        // 2) pipe.Close()
        // Now pipe.Close() can return before the data is read on the other end of the pipe and written to the disk
        // Hence an immediate Read() on the file can return incorrect data.
        if let Some(can_close) = &self.can_close {
            can_close.close();
            can_close.wait().await;
        }

        // Recycle the buffer.
        if let (Some(byte_buf), Some(pool)) = (self.byte_buf.take(), &self.pool) {
            pool.put(byte_buf);
        }
        error
    }
}

// newStreamingBitrotWriterBuffer returns streaming bitrot writer implementation.
// The output is appended to the supplied shared buffer.
pub fn new_streaming_bitrot_writer_buffer(buffer: Arc<std::sync::Mutex<Vec<u8>>>, algo: BitrotAlgorithm, shard_size: i64) -> ShardWriter {
    ShardWriter::Streaming(StreamingBitrotWriter {
        iow: ShardSink::Memory(buffer),
        hash: algo.new(),
        shard_size: shard_size,
        can_close: None,
        close_with_err: Box::new(|_: &Error| {}),
        byte_buf: None,
        pool: None,
        finished: false,
    })
}

// The size of the shard file: the data plus the bitrot checksums (-1 for compressed objects, whose length is unknown).
fn stream_total_size(length: i64, shard_size: i64, hsize: usize) -> i64 {
    if length == -1 {
        return -1;
    }
    ceil_frac(length, shard_size) * (hsize as i64) + length
}

// Where a streaming bitrot writer puts its shard file and how it is protected: `length` is the data size (-1 when unknown).
#[derive(Clone, Copy)]
pub struct ShardFileSpec<'a> {
    pub origvolume: &'a str,
    pub volume: &'a str,
    pub file_path: &'a str,
    pub length: i64,
    pub algo: BitrotAlgorithm,
    pub shard_size: i64,
}

// Returns streaming bitrot writer implementation.
pub(crate) fn new_streaming_bitrot_writer(disk: Arc<dyn StorageAPI>, file: &ShardFileSpec, io: ShardIo) -> StreamingBitrotWriter {
    let ShardFileSpec { origvolume, volume, file_path, length, algo, shard_size } = *file;
    let hasher = algo.new();
    let ShardIo { drive_timeout, pool } = io;
    let buffer = pool.get_value();
    let rb = ringbuffer::new_buffer(buffer.clone() /* buf[:cap(buf)] */).set_blocking(true);

    let rb_close = rb.clone();
    let can_close = TaskTracker::new();
    let hsize = hasher.size();
    let bw = StreamingBitrotWriter {
        iow: ShardSink::Ring(ioutil::new_deadline_writer(rb.write_closer(), drive_timeout)),
        close_with_err: Box::new(move |err: &Error| rb_close.close_with_error(Some(ringbuffer::RbErr::Other(err.to_string())))),
        hash: hasher,
        shard_size: shard_size,
        can_close: Some(can_close.clone()),
        byte_buf: Some(buffer),
        pool: Some(pool),
        finished: false,
    };
    let origvolume = origvolume.to_string();
    let volume = volume.to_string();
    let file_path = file_path.to_string();
    let disk = disk.clone();
    can_close.spawn(async move {
        let total_file_size = stream_total_size(length, shard_size, hsize);
        let mut rbr = BitrotRingReader(rb.clone());
        let res = disk.create_file(&Ctx::background(), origvolume.to_string(), StoragePath::new(volume.to_string(), file_path.to_string()), FileSource { size: total_file_size, reader: &mut rbr }).await;
        rb.close_with_error(res.err().map(|error| ringbuffer::RbErr::Other(error.to_string())));
    });
    bw
}

// ReadAt() implementation which verifies the bitrot hash available as part of the stream.
pub(crate) struct StreamingBitrotReader {
    pub disk: Arc<dyn StorageAPI>,
    pub data: Vec<u8>,
    pub rc: Option<Box<dyn AsyncRead + Send + Unpin>>,
    pub volume: String,
    pub file_path: String,
    pub till_offset: i64,
    pub curr_offset: i64,
    pub hash: BitrotHash,
    pub shard_size: i64,
    pub hash_bytes: Vec<u8>,
}

impl StreamingBitrotReader {
    pub async fn read_at_offset(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        if offset % self.shard_size != 0 {
            // Offset should always be aligned to b.shardSize
            // Can never happen unless there are programmer bugs
            return Err(StorageError::Unexpected.into());
        }
        if self.rc.is_none() {
            // For the first ReadAt() call we need to open the stream for reading.
            self.curr_offset = offset;
            let stream_offset = (offset / self.shard_size) * (self.hash.size() as i64) + offset;
            if self.data.is_empty() && self.till_offset != stream_offset {
                self.rc = Some(Box::new(self.disk.read_file_stream(&Ctx::background(), StoragePath::new(self.volume.to_string(), self.file_path.to_string()), stream_offset, self.till_offset - stream_offset).await?));
            } else {
                let mut mem = std::io::Cursor::new(self.data.clone());
                mem.set_position(stream_offset.max(0) as u64);
                self.rc = Some(Box::new(mem.take((self.till_offset - stream_offset).max(0) as u64)));
            }
        }
        if offset != self.curr_offset {
            // Can never happen unless there are programmer bugs
            return Err(StorageError::Unexpected.into());
        }
        self.hash.reset();
        let rc = self.rc.as_mut().unwrap();
        rc.read_exact(&mut self.hash_bytes).await?;
        rc.read_exact(buffer).await?;
        let _ = self.hash.write_from(buffer); // Go ignores the returned error
        if self.hash.sum(&[]) != self.hash_bytes {
            return Err(StorageError::FileCorrupt.into());
        }
        self.curr_offset += buffer.len() as i64;
        Ok(buffer.len())
    }
}

#[async_trait::async_trait]
impl ReadAt for StreamingBitrotReader {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        StreamingBitrotReader::read_at_offset(self, buffer, offset).await
    }

    // the stream is released by dropping it
    async fn close(&mut self) {
        self.rc = None;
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
    let hasher = algo.new();
    let hsize = hasher.size();
    StreamingBitrotReader {
        disk: disk,
        data: data,
        rc: None,
        volume: volume.to_string(),
        file_path: file_path.to_string(),
        till_offset: ceil_frac(till_offset, shard_size) * (hsize as i64) + till_offset,
        curr_offset: 0,
        hash: hasher,
        shard_size: shard_size,
        hash_bytes: vec![0u8; hsize],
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
