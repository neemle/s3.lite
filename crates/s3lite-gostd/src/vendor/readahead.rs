//! vendor shim `readahead` (owner: G3) -- stand-in for github.com/klauspost/readahead.
//!
//! A background thread reads fixed-size blocks from the source and hands them over through a bounded
//! channel, so the consumer always has the next block ready.
//!
//! Sources: anything implementing `ReadAheadSource` -- `SyncSource(Box<dyn std::io::Read + Send>)` and every
//! `tokio::io::AsyncRead + Send + Unpin + 'static` (driven with `Handle::block_on` from the reader thread).
//! The resulting `Reader` implements `std::io::Read`, `&Reader: Read` and `tokio::io::AsyncRead`
//! (the latter blocks the polling thread while waiting for a block -- TODO(port): proper async hand-off).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::io::Read;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::task::{Context, Poll};

// ---- source adaption -----------------------------------------------------------------------------

/// Anything that can be read from in the background.
pub trait ReadAheadSource: Send + 'static {
    fn into_source(self) -> Box<dyn Read + Send>;
}

/// Wrapper for a blocking source (a bare `Box<dyn Read + Send>` impl would overlap with the AsyncRead blanket impl
/// below, since `Box<T>: AsyncRead` is possible upstream).
pub struct SyncSource(pub Box<dyn Read + Send>);

impl ReadAheadSource for SyncSource {
    fn into_source(self) -> Box<dyn Read + Send> {
        self.0
    }
}

impl<T: tokio::io::AsyncRead + Send + Unpin + 'static> ReadAheadSource for T {
    fn into_source(self) -> Box<dyn Read + Send> {
        Box::new(AsyncToSync { r: self, handle: tokio::runtime::Handle::try_current().ok(), rt: None })
    }
}

struct AsyncToSync<T> {
    r: T,
    handle: Option<tokio::runtime::Handle>,
    rt: Option<tokio::runtime::Runtime>,
}

impl<T: tokio::io::AsyncRead + Send + Unpin + 'static> Read for AsyncToSync<T> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use tokio::io::AsyncReadExt;
        if self.handle.is_none() && self.rt.is_none() {
            self.rt = Some(tokio::runtime::Builder::new_current_thread().enable_all().build()?);
        }
        let fut = self.r.read(buf);
        match (&self.handle, &self.rt) {
            (Some(h), _) => h.block_on(fut),
            (None, Some(rt)) => rt.block_on(fut),
            _ => unreachable!(),
        }
    }
}

// ---- Reader ------------------------------------------------------------------------------------

struct Block {
    data: Vec<u8>,
    err: Option<std::io::Error>, // a read error ends the stream after `data`
    eof: bool,                   // clean end of stream after `data`
}

struct Cur {
    data: Vec<u8>,
    pos: usize,
    err: Option<std::io::Error>,
    eof: bool,
    finished: bool,
}

pub struct Reader {
    rx: std::sync::Mutex<Option<Receiver<Block>>>,
    cur: std::sync::Mutex<Cur>,
    closed: Arc<AtomicBool>,
}

/// NewReader returns a reader that will asynchronously read from the supplied reader into 4 buffers of 1MB each.
pub fn NewReader<R: ReadAheadSource>(rd: R) -> Result<Reader> {
    NewReaderSize(rd, 4, 1 << 20)
}

/// NewReaderSize returns a reader with a custom number of buffers and size.
/// buffers is the number of buffers (at least 2), size is the size of each buffer in bytes.
pub fn NewReaderSize<R: ReadAheadSource>(rd: R, buffers: usize, size: usize) -> Result<Reader> {
    if size == 0 {
        return Err(anyhow!("readahead: invalid buffer size"));
    }
    if buffers < 2 {
        return Err(anyhow!("readahead: invalid number of buffers"));
    }
    Ok(start(rd.into_source(), buffers, size))
}

/// NewReaderBuffer will use the supplied buffers to read ahead. All buffers must have the same size.
/// A minimum of two buffers must be supplied.
/// TODO(port): the supplied buffers are not reused (only their count and size are); every block is a fresh Vec.
pub fn NewReaderBuffer<R: ReadAheadSource>(rd: R, buffers: Vec<Vec<u8>>) -> Result<Reader> {
    if buffers.len() < 2 {
        return Err(anyhow!("readahead: invalid number of buffers"));
    }
    let size = buffers[0].len();
    if size == 0 {
        return Err(anyhow!("readahead: invalid buffer size"));
    }
    for b in buffers.iter() {
        if b.len() != size {
            return Err(anyhow!("readahead: all buffers must have the same size"));
        }
    }
    Ok(start(rd.into_source(), buffers.len(), size))
}

fn start(mut src: Box<dyn Read + Send>, buffers: usize, size: usize) -> Reader {
    // One block is being filled by the thread, `buffers - 1` can be queued.
    let (tx, rx): (SyncSender<Block>, Receiver<Block>) = sync_channel(buffers - 1);
    let closed = Arc::new(AtomicBool::new(false));
    let c2 = closed.clone();
    std::thread::spawn(move || {
        loop {
            if c2.load(Ordering::SeqCst) {
                return;
            }
            let mut data = vec![0u8; size];
            let mut n = 0usize;
            let mut err: Option<std::io::Error> = None;
            let mut eof = false;
            // io.ReadFull
            while n < size {
                match src.read(&mut data[n..]) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(k) => n += k,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        err = Some(e);
                        break;
                    }
                }
            }
            data.truncate(n);
            let last = eof || err.is_some();
            if tx.send(Block { data, err, eof }).is_err() {
                return; // reader closed
            }
            if last {
                return;
            }
        }
    });
    Reader {
        rx: std::sync::Mutex::new(Some(rx)),
        cur: std::sync::Mutex::new(Cur { data: Vec::new(), pos: 0, err: None, eof: false, finished: false }),
        closed,
    }
}

impl Reader {
    /// Read reads data into p. It returns the number of bytes read (0 at EOF).
    pub fn Read(&self, p: &mut [u8]) -> std::io::Result<usize> {
        if p.is_empty() {
            return Ok(0);
        }
        let mut cur = self.cur.lock().unwrap();
        loop {
            if cur.pos < cur.data.len() {
                let n = std::cmp::min(p.len(), cur.data.len() - cur.pos);
                p[..n].copy_from_slice(&cur.data[cur.pos..cur.pos + n]);
                cur.pos += n;
                return Ok(n);
            }
            // Current block drained.
            if cur.finished {
                if let Some(e) = cur.err.take() {
                    return Err(e);
                }
                return Ok(0); // io.EOF
            }
            if self.closed.load(Ordering::SeqCst) {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "readahead: read after close"));
            }
            let blk = {
                let rx = self.rx.lock().unwrap();
                match rx.as_ref() {
                    Some(rx) => rx.recv(),
                    None => return Err(std::io::Error::new(std::io::ErrorKind::Other, "readahead: read after close")),
                }
            };
            match blk {
                Ok(b) => {
                    cur.data = b.data;
                    cur.pos = 0;
                    if b.eof || b.err.is_some() {
                        cur.finished = true;
                        cur.err = b.err;
                        cur.eof = b.eof;
                    }
                }
                Err(_) => {
                    cur.finished = true;
                    cur.eof = true;
                }
            }
        }
    }

    /// Close will close the underlying reader (stops the read-ahead thread; the source is released
    /// once the thread notices).
    pub fn Close(&self) -> Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        // Dropping the receiver unblocks and terminates the background thread.
        *self.rx.lock().unwrap() = None;
        Ok(())
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.Close();
    }
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        Reader::Read(self, buf)
    }
}

impl Read for &Reader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        Reader::Read(*self, buf)
    }
}

impl tokio::io::AsyncRead for Reader {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        // TODO(port): blocks the executor thread while waiting for the next block.
        let dst = buf.initialize_unfilled();
        match self.get_mut().Read(dst) {
            Ok(n) => {
                buf.advance(n);
                Poll::Ready(Ok(()))
            }
            Err(e) => Poll::Ready(Err(e)),
        }
    }
}
