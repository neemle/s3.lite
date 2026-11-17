//! PORT OF go-src/cmd/bitrot-streaming.go (215 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::task::TaskTracker;
use crate::internal::http as xhttp;
use crate::internal::ioutil;
use crate::internal::ringbuffer;

// Where a streaming bitrot writer puts its bytes: the ring buffer a drive writer drains (with a per-write deadline),
// or a shared in-memory buffer (inline data).
pub enum ShardSink {
    Ring(ioutil::DeadlineWriter),
    Memory(Arc<std::sync::Mutex<Vec<u8>>>),
}

impl ShardSink {
    async fn write(&mut self, p: &[u8]) -> Result<usize> {
        match self {
            ShardSink::Ring(w) => w.Write(p).await,
            ShardSink::Memory(buf) => {
                buf.lock().unwrap().extend_from_slice(p);
                Ok(p.len())
            }
        }
    }

    async fn close(&mut self) -> Result<()> {
        match self {
            ShardSink::Ring(w) => w.Close(),
            ShardSink::Memory(_) => Ok(()),
        }
    }
}

// Calculates bitrot in chunks and writes the hash into the stream.
pub struct streamingBitrotWriter {
    pub iow: ShardSink,
    pub closeWithErr: Box<dyn Fn(&Error) + Send + Sync>,
    pub h: BitrotHash,
    pub shardSize: i64,
    pub canClose: Option<TaskTracker>,
    pub byteBuf: Option<Vec<u8>>,
    // The pool `byteBuf` came from and goes back to on Close.
    pub pool: Option<Arc<crate::internal::bpool::BytePoolCap>>,
    pub finished: bool,
}

impl streamingBitrotWriter {
    pub async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        if p.is_empty() {
            return Ok(0);
        }
        self.admitBlock(p.len())?;
        self.h.Reset();
        let _ = self.h.Write(p); // Go ignores the returned error
        let hashBytes = self.h.Sum(&[]);
        let res = self.writeHashed(&hashBytes, p).await;
        res.inspect_err(|err| (self.closeWithErr)(err))
    }

    // Checks that a block of `len` bytes may be written; a block shorter than the shard size is the last one.
    fn admitBlock(&mut self, len: usize) -> Result<()> {
        if self.finished {
            return Err(anyhow!("bitrot write not allowed"));
        }
        if len as i64 > self.shardSize {
            return Err(anyhow!("unexpected bitrot buffer size"));
        }
        if (len as i64) < self.shardSize {
            self.finished = true;
        }
        Ok(())
    }

    // Writes the hash and then the block to the sink.
    async fn writeHashed(&mut self, hashBytes: &[u8], p: &[u8]) -> Result<usize> {
        self.iow.write(hashBytes).await?;
        let n = self.iow.write(p).await?;
        if n != p.len() {
            return Err(anyhow::Error::new(s3lite_errkit::short_write()));
        }
        Ok(n)
    }

    pub async fn Close(&mut self) -> Result<()> {
        // Close the underlying writer.
        // This will also flush the ring buffer if used.
        let err = self.iow.close().await;

        // Wait for all data to be written before returning else it causes race conditions.
        // Race condition is because of io.PipeWriter implementation. i.e consider the following
        // sequent of operations:
        // 1) pipe.Write()
        // 2) pipe.Close()
        // Now pipe.Close() can return before the data is read on the other end of the pipe and written to the disk
        // Hence an immediate Read() on the file can return incorrect data.
        if let Some(canClose) = &self.canClose {
            canClose.close();
            canClose.wait().await;
        }

        // Recycle the buffer.
        if let (Some(byteBuf), Some(pool)) = (self.byteBuf.take(), &self.pool) {
            pool.Put(byteBuf);
        }
        err
    }
}

// newStreamingBitrotWriterBuffer returns streaming bitrot writer implementation.
// The output is appended to the supplied shared buffer.
pub fn newStreamingBitrotWriterBuffer(buf: Arc<std::sync::Mutex<Vec<u8>>>, algo: BitrotAlgorithm, shardSize: i64) -> ShardWriter {
    ShardWriter::Streaming(streamingBitrotWriter {
        iow: ShardSink::Memory(buf),
        h: algo.New(),
        shardSize: shardSize,
        canClose: None,
        closeWithErr: Box::new(|_: &Error| {}),
        byteBuf: None,
        pool: None,
        finished: false,
    })
}

// The size of the shard file: the data plus the bitrot checksums (-1 for compressed objects, whose length is unknown).
fn streamTotalSize(length: i64, shardSize: i64, hsize: usize) -> i64 {
    if length == -1 {
        return -1;
    }
    ceilFrac(length, shardSize) * (hsize as i64) + length
}

// Where a streaming bitrot writer puts its shard file and how it is protected: `length` is the data size (-1 when unknown).
#[derive(Clone, Copy)]
pub struct ShardFileSpec<'a> {
    pub origvolume: &'a str,
    pub volume: &'a str,
    pub filePath: &'a str,
    pub length: i64,
    pub algo: BitrotAlgorithm,
    pub shardSize: i64,
}

// Returns streaming bitrot writer implementation.
pub fn newStreamingBitrotWriter(disk: Arc<dyn StorageAPI>, file: &ShardFileSpec, io: ShardIo) -> streamingBitrotWriter {
    let ShardFileSpec { origvolume, volume, filePath, length, algo, shardSize } = *file;
    let h = algo.New();
    let ShardIo { driveTimeout, pool } = io;
    let buf = pool.Get();
    let rb = ringbuffer::NewBuffer(buf.clone() /* buf[:cap(buf)] */).SetBlocking(true);

    let rbClose = rb.clone();
    let canClose = TaskTracker::new();
    let hsize = h.Size();
    let bw = streamingBitrotWriter {
        iow: ShardSink::Ring(ioutil::NewDeadlineWriter(rb.WriteCloser(), driveTimeout)),
        closeWithErr: Box::new(move |err: &Error| rbClose.CloseWithError(Some(ringbuffer::RbErr::Other(err.to_string())))),
        h: h,
        shardSize: shardSize,
        canClose: Some(canClose.clone()),
        byteBuf: Some(buf),
        pool: Some(pool),
        finished: false,
    };
    let origvolume = origvolume.to_string();
    let volume = volume.to_string();
    let filePath = filePath.to_string();
    let disk = disk.clone();
    canClose.spawn(async move {
        let totalFileSize = streamTotalSize(length, shardSize, hsize);
        let mut rbr = bitrotRingReader(rb.clone());
        let res = disk.CreateFile(&Ctx::background(), origvolume.to_string(), StoragePath::new(volume.to_string(), filePath.to_string()), FileSource { size: totalFileSize, reader: &mut rbr }).await;
        rb.CloseWithError(res.err().map(|e| ringbuffer::RbErr::Other(e.to_string())));
    });
    bw
}

// ReadAt() implementation which verifies the bitrot hash available as part of the stream.
pub struct streamingBitrotReader {
    pub disk: Arc<dyn StorageAPI>,
    pub data: Vec<u8>,
    pub rc: Option<Box<dyn AsyncRead + Send + Unpin>>,
    pub volume: String,
    pub filePath: String,
    pub tillOffset: i64,
    pub currOffset: i64,
    pub h: BitrotHash,
    pub shardSize: i64,
    pub hashBytes: Vec<u8>,
}

impl streamingBitrotReader {
    pub async fn ReadAt(&mut self, buf: &mut [u8], offset: i64) -> Result<usize> {
        if offset % self.shardSize != 0 {
            // Offset should always be aligned to b.shardSize
            // Can never happen unless there are programmer bugs
            return Err(StorageError::Unexpected.into());
        }
        if self.rc.is_none() {
            // For the first ReadAt() call we need to open the stream for reading.
            self.currOffset = offset;
            let streamOffset = (offset / self.shardSize) * (self.h.Size() as i64) + offset;
            if self.data.is_empty() && self.tillOffset != streamOffset {
                self.rc = Some(Box::new(self.disk.ReadFileStream(&Ctx::background(), StoragePath::new(self.volume.to_string(), self.filePath.to_string()), streamOffset, self.tillOffset - streamOffset).await?));
            } else {
                let mut mem = std::io::Cursor::new(self.data.clone());
                mem.set_position(streamOffset.max(0) as u64);
                self.rc = Some(Box::new(mem.take((self.tillOffset - streamOffset).max(0) as u64)));
            }
        }
        if offset != self.currOffset {
            // Can never happen unless there are programmer bugs
            return Err(StorageError::Unexpected.into());
        }
        self.h.Reset();
        let rc = self.rc.as_mut().unwrap();
        rc.read_exact(&mut self.hashBytes).await?;
        rc.read_exact(buf).await?;
        let _ = self.h.Write(buf); // Go ignores the returned error
        if self.h.Sum(&[]) != self.hashBytes {
            return Err(StorageError::FileCorrupt.into());
        }
        self.currOffset += buf.len() as i64;
        Ok(buf.len())
    }
}

#[async_trait::async_trait]
impl ReadAt for streamingBitrotReader {
    async fn read_at(&mut self, buf: &mut [u8], offset: i64) -> Result<usize> {
        streamingBitrotReader::ReadAt(self, buf, offset).await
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
    pub filePath: &'a str,
    pub tillOffset: i64,
    pub algo: BitrotAlgorithm,
    pub shardSize: i64,
}

// Returns streaming bitrot reader implementation.
pub fn newStreamingBitrotReader(disk: Arc<dyn StorageAPI>, data: Vec<u8>, file: &ShardReadSpec) -> streamingBitrotReader {
    let ShardReadSpec { volume, filePath, tillOffset, algo, shardSize } = *file;
    let h = algo.New();
    let hsize = h.Size();
    streamingBitrotReader {
        disk: disk,
        data: data,
        rc: None,
        volume: volume.to_string(),
        filePath: filePath.to_string(),
        tillOffset: ceilFrac(tillOffset, shardSize) * (hsize as i64) + tillOffset,
        currOffset: 0,
        h: h,
        shardSize: shardSize,
        hashBytes: vec![0u8; hsize],
    }
}

// bitrotRingReader is the read side of a ring buffer as a tokio AsyncRead.
// TODO(port): RingBuffer.Read blocks on a condvar; it is driven with block_in_place.
pub struct bitrotRingReader(pub Arc<ringbuffer::RingBuffer>);

impl tokio::io::AsyncRead for bitrotRingReader {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let rb = this.0.clone();
        let dst = buf.initialize_unfilled();
        let (n, err) = s3lite_rt::blocking(|| rb.Read(dst));
        if n > 0 {
            buf.advance(n);
            return std::task::Poll::Ready(Ok(()));
        }
        match err {
            None | Some(ringbuffer::RbErr::EOF) => std::task::Poll::Ready(Ok(())),
            Some(e) => std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::Other, e))),
        }
    }
}
