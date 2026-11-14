//! PORT OF go-src/cmd/bitrot-streaming.go (215 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context;
use crate::vendor::hash;
use crate::vendor::io;
use crate::vendor::sync::WaitGroup;
use crate::internal::http as xhttp;
use crate::internal::ioutil;
use crate::internal::ringbuffer;

// Calculates bitrot in chunks and writes the hash into the stream.
pub struct streamingBitrotWriter {
    pub iow: Box<dyn io::WriteCloser>,
    pub closeWithErr: Box<dyn Fn(Error) + Send + Sync>,
    pub h: Box<dyn hash::Hash>,
    pub shardSize: i64,
    pub canClose: Option<Arc<WaitGroup>>,
    pub byteBuf: Option<Vec<u8>>,
    pub finished: bool,
}

impl streamingBitrotWriter {
    pub async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        if p.len() == 0 {
            return Ok(0);
        }
        if self.finished {
            return Err(anyhow!("bitrot write not allowed"));
        }
        if p.len() as i64 > self.shardSize {
            return Err(anyhow!("unexpected bitrot buffer size"));
        }
        if (p.len() as i64) < self.shardSize {
            self.finished = true;
        }
        self.h.Reset();
        let _ = self.h.Write(p); // Go ignores the returned error
        let hashBytes = self.h.Sum(&[]);
        if let Err(err) = self.iow.Write(&hashBytes).await {
            (self.closeWithErr)(OwnedErr(&err));
            return Err(err);
        }
        let n = match self.iow.Write(p).await {
            Ok(n) => n,
            Err(err) => {
                (self.closeWithErr)(OwnedErr(&err));
                return Err(err);
            }
        };
        if n != p.len() {
            let err = io::ErrShortWrite.clone();
            (self.closeWithErr)(OwnedErr(&err));
            return Err(err);
        }
        Ok(n)
    }

    pub async fn Close(&mut self) -> Result<()> {
        // Close the underlying writer.
        // This will also flush the ring buffer if used.
        let err = self.iow.Close().await;

        // Wait for all data to be written before returning else it causes race conditions.
        // Race condition is because of io.PipeWriter implementation. i.e consider the following
        // sequent of operations:
        // 1) pipe.Write()
        // 2) pipe.Close()
        // Now pipe.Close() can return before the data is read on the other end of the pipe and written to the disk
        // Hence an immediate Read() on the file can return incorrect data.
        if let Some(canClose) = &self.canClose {
            canClose.Wait().await;
        }

        // Recycle the buffer.
        if let Some(byteBuf) = self.byteBuf.take() {
            globalBytePoolCap.Load().Put(byteBuf);
        }
        err
    }
}

#[async_trait::async_trait]
impl io::Writer for streamingBitrotWriter {
    async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        streamingBitrotWriter::Write(self, p).await
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_closer(&mut self) -> Option<&mut dyn io::Closer> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl io::Closer for streamingBitrotWriter {
    async fn Close(&mut self) -> Result<()> {
        streamingBitrotWriter::Close(self).await
    }
}

// newStreamingBitrotWriterBuffer returns streaming bitrot writer implementation.
// The output is written to the supplied writer w.
pub fn newStreamingBitrotWriterBuffer(w: Box<dyn io::Writer>, algo: BitrotAlgorithm, shardSize: i64) -> Box<dyn io::Writer> {
    Box::new(streamingBitrotWriter {
        iow: Box::new(bitrotNopWriteCloser(w)),
        h: algo.New(),
        shardSize: shardSize,
        canClose: None,
        closeWithErr: Box::new(|err: Error| {}),
        byteBuf: None,
        finished: false,
    })
}

// Returns streaming bitrot writer implementation.
pub fn newStreamingBitrotWriter(disk: Arc<dyn StorageAPI>, origvolume: &str, volume: &str, filePath: &str, length: i64, algo: BitrotAlgorithm, shardSize: i64) -> streamingBitrotWriter {
    let h = algo.New();
    let buf = globalBytePoolCap.Load().Get();
    let rb = ringbuffer::NewBuffer(buf.clone() /* buf[:cap(buf)] */).SetBlocking(true);

    let rbClose = rb.clone();
    let canClose = Arc::new(WaitGroup::default());
    let hsize = h.Size();
    let bw = streamingBitrotWriter {
        iow: Box::new(bitrotDeadlineWriter(ioutil::NewDeadlineWriter(rb.WriteCloser(), globalDriveConfig.read().GetMaxTimeout()))),
        closeWithErr: Box::new(move |err: Error| rbClose.CloseWithError(Some(ringbuffer::RbErr::Other(err.to_string())))),
        h: h,
        shardSize: shardSize,
        canClose: Some(canClose.clone()),
        byteBuf: Some(buf),
        finished: false,
    };
    bw.canClose.as_ref().unwrap().Add(1);
    let origvolume = origvolume.to_string();
    let volume = volume.to_string();
    let filePath = filePath.to_string();
    let disk = disk.clone();
    tokio::spawn(async move {
        // defer bw.canClose.Done()

        let mut totalFileSize = -1i64; // For compressed objects length will be unknown (represented by length=-1)
        if length != -1 {
            let bitrotSumsTotalSize = ceilFrac(length, shardSize) * (hsize as i64); // Size used for storing bitrot checksums.
            totalFileSize = bitrotSumsTotalSize + length;
        }
        let mut rbr = bitrotRingReader(rb.clone());
        let res = disk.CreateFile(&context::TODO(), origvolume.to_string(), StoragePath::new(volume.to_string(), filePath.to_string()), FileSource { size: totalFileSize, reader: &mut rbr }).await;
        rb.CloseWithError(res.err().map(|e| ringbuffer::RbErr::Other(e.to_string())));
        canClose.Done();
    });
    bw
}

// ReadAt() implementation which verifies the bitrot hash available as part of the stream.
pub struct streamingBitrotReader {
    pub disk: Arc<dyn StorageAPI>,
    pub data: Vec<u8>,
    pub rc: Option<Box<dyn io::Reader>>,
    pub volume: String,
    pub filePath: String,
    pub tillOffset: i64,
    pub currOffset: i64,
    pub h: Box<dyn hash::Hash>,
    pub shardSize: i64,
    pub hashBytes: Vec<u8>,
}

impl streamingBitrotReader {
    pub async fn Close(&mut self) -> Result<()> {
        let rc = match self.rc.as_mut() {
            None => return Ok(()),
            Some(rc) => rc,
        };
        if rc.as_closer().is_some() {
            // drain the body for connection reuse at network layer.
            // xhttp.DrainBody(io.NopCloser(rc)): drain the remaining body.
            let mut sink = [0u8; 8192];
            loop {
                match rc.Read(&mut sink).await {
                    Ok(n) if n > 0 => continue,
                    _ => break,
                }
            }
            return rc.as_closer().unwrap().Close().await;
        }
        Ok(())
    }

    pub async fn ReadAt(&mut self, buf: &mut [u8], offset: i64) -> Result<usize> {
        if offset % self.shardSize != 0 {
            // Offset should always be aligned to b.shardSize
            // Can never happen unless there are programmer bugs
            return Err(errUnexpected.clone().into());
        }
        if self.rc.is_none() {
            // For the first ReadAt() call we need to open the stream for reading.
            self.currOffset = offset;
            let streamOffset = (offset / self.shardSize) * (self.h.Size() as i64) + offset;
            if self.data.len() == 0 && self.tillOffset != streamOffset {
                self.rc = Some(Box::new(io::AsyncReader(self.disk.ReadFileStream(&context::TODO(), StoragePath::new(self.volume.to_string(), self.filePath.to_string()), streamOffset, self.tillOffset - streamOffset).await?)));
            } else {
                self.rc = Some(Box::new(io::NewSectionReader(io::NewBytesReader(self.data.clone()), streamOffset, self.tillOffset - streamOffset)));
            }
        }
        if offset != self.currOffset {
            // Can never happen unless there are programmer bugs
            return Err(errUnexpected.clone().into());
        }
        self.h.Reset();
        let rc = self.rc.as_mut().unwrap();
        io::ReadFull(&mut **rc, &mut self.hashBytes).await?;
        io::ReadFull(&mut **rc, buf).await?;
        let _ = self.h.Write(buf); // Go ignores the returned error
        if self.h.Sum(&[]) != self.hashBytes {
            return Err(errFileCorrupt.clone().into());
        }
        self.currOffset += buf.len() as i64;
        Ok(buf.len())
    }
}

#[async_trait::async_trait]
impl io::ReaderAt for streamingBitrotReader {
    async fn ReadAt(&mut self, buf: &mut [u8], offset: i64) -> Result<usize> {
        streamingBitrotReader::ReadAt(self, buf, offset).await
    }
    fn as_closer(&mut self) -> Option<&mut dyn io::Closer> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl io::Closer for streamingBitrotReader {
    async fn Close(&mut self) -> Result<()> {
        streamingBitrotReader::Close(self).await
    }
}

// Returns streaming bitrot reader implementation.
pub fn newStreamingBitrotReader(disk: Arc<dyn StorageAPI>, data: Vec<u8>, volume: &str, filePath: &str, tillOffset: i64, algo: BitrotAlgorithm, shardSize: i64) -> streamingBitrotReader {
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

// bitrotNopWriteCloser is ioutil.NopCloser(w) for an io::Writer: Close is a no-op.
pub struct bitrotNopWriteCloser(pub Box<dyn io::Writer>);

#[async_trait::async_trait]
impl io::Writer for bitrotNopWriteCloser {
    async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.0.Write(p).await
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_closer(&mut self) -> Option<&mut dyn io::Closer> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl io::Closer for bitrotNopWriteCloser {
    async fn Close(&mut self) -> Result<()> {
        Ok(())
    }
}

// bitrotDeadlineWriter exposes an ioutil::DeadlineWriter as an io::WriteCloser.
pub struct bitrotDeadlineWriter(pub ioutil::DeadlineWriter);

#[async_trait::async_trait]
impl io::Writer for bitrotDeadlineWriter {
    async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.0.Write(p).await
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_closer(&mut self) -> Option<&mut dyn io::Closer> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl io::Closer for bitrotDeadlineWriter {
    async fn Close(&mut self) -> Result<()> {
        self.0.Close()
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
        let (n, err) = crate::vendor::util::blocking(|| rb.Read(dst));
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
