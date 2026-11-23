use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::future::Future;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicI64, Ordering};
use futures::FutureExt;
use tokio_util::sync::CancellationToken;
use crate::domain::kernel::bpool;
use s3lite_sysio::disk;
use s3lite_rt::io::IoCloser;
use crate::internal::ioutil::ioutil::io_write_closer::IoWriteCloser;
use crate::internal::ioutil::ioutil::read_chunk::{read_chunk, write_chunk};
use crate::internal::ioutil::ioutil::constants::{DEADLINE_WORK_PANICS, MAX_DEADLINE_WORK_PANIC_STACKS, O_DIRECT_POOL_MEDIUM};
use crate::internal::ioutil::ioutil::aligned_byte_pool::AlignedBytePool;
use crate::internal::ioutil::ioutil::ioret::Ioret;
use crate::internal::ioutil::ioutil::deadline_worker::DeadlineWorker;
use crate::internal::ioutil::ioutil::deadline_writer::DeadlineWriter;
use crate::internal::ioutil::ioutil::skip_reader::SkipReader;
use crate::internal::ioutil::ioutil::writer_only::WriterOnly;
use crate::internal::ioutil::ioutil::chunk_write::ChunkWrite;

// io_ReadFull - stand-in for io.ReadFull; both io.EOF (nothing read) and io.ErrUnexpectedEOF (a short read) are reported as
// ErrorKind::UnexpectedEof, with Go's two texts "EOF" and "unexpected EOF".
pub fn io_read_full(reader: &mut dyn Read, buffer: &mut [u8]) -> (usize, Option<std::io::Error>) {
    let mut n = 0;
    while n < buffer.len() {
        match reader.read(&mut buffer[n..]) {
            Ok(0) => return (n, Some(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, if n == 0 { "EOF" } else { "unexpected EOF" }))),
            Ok(bytes_read) => n += bytes_read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return (n, Some(error)),
        }
    }
    (n, None)
}

// io_CopyBuffer - stand-in for io.CopyBuffer
pub fn io_copy_buffer(destination: &mut dyn Write, source: &mut dyn Read, buffer: &mut [u8]) -> std::io::Result<i64> {
    let mut written: i64 = 0;
    loop {
        let nr = match source.read(buffer) {
            Ok(0) => return Ok(written),
            Ok(n) => n,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        destination.write_all(&buffer[..nr])?;
        written += nr as i64;
    }
}

// NewAlignedBytePool creates a new pool with the specified size.
pub fn new_aligned_byte_pool(sz: usize) -> AlignedBytePool {
    // TODO(port): assumes bpool::Pool::new(New: Fn() -> T)
    AlignedBytePool {
        size: sz,
        pool: bpool::Pool {
            new: Some(Box::new(move || {
                let block = disk::aligned_block(sz);
                Box::new(block)
            })),
            items: parking_lot::Mutex::new(Vec::new()),
        },
    }
}

// WithDeadline will execute a function with a deadline and return a value of a given type.
// If the deadline/context passes before the function finishes executing,
// the zero value and the context error is returned.
pub async fn with_deadline<V, F, Fut>(ctx: CancellationToken, timeout: Duration, work: F) -> Result<V>
where
    V: Send + 'static,
    F: FnOnce(CancellationToken) -> Fut + Send + 'static,
    Fut: Future<Output = Result<V>> + Send + 'static,
{
    let ctx = ctx.child_token(); // context.WithTimeout(ctx, timeout); defer cancel()

    let (sender, receiver) = tokio::sync::oneshot::channel::<Ioret<V>>();
    let wctx = ctx.clone();
    tokio::spawn(run_deadline_work(work, wctx, sender));

    let res = tokio::select! {
        received = receiver => into_result(received),
        _ = ctx.cancelled() => Err(anyhow!("context canceled")),
        _ = tokio::time::sleep(timeout) => Err(anyhow!("context deadline exceeded")),
    };
    ctx.cancel();
    res
}

// runDeadlineWork runs `work` on its own task and sends the outcome on `c`.
async fn run_deadline_work<V, F, Fut>(work: F, wctx: CancellationToken, sender: tokio::sync::oneshot::Sender<Ioret<V>>)
where
    F: FnOnce(CancellationToken) -> Fut,
    Fut: Future<Output = Result<V>>,
{
    // work() runs on a goroutine of its own, so a panic inside it is
    // reachable by no recover() the caller can install: net/http and
    // internal/grid each recover only on the goroutine they own. Left
    // unhandled it terminates the entire process, which turns any
    // malformed internode payload that trips a bug in work() into a
    // remote node kill. Convert it to an error, the way the grid and HTTP
    // request boundaries already do, and leave the stack on stderr so the
    // underlying bug stays diagnosable.
    let outcome = std::panic::AssertUnwindSafe(async move { work(wctx).await }).catch_unwind().await;
    let out = match outcome {
        Err(panic_payload) => report_deadline_work_panic(&*panic_payload),
        Ok(Ok(value)) => Ioret { val: Some(value), err: None },
        Ok(Err(error)) => Ioret { val: None, err: Some(error) },
    };
    let _ = sender.send(out);
}

// reportDeadlineWorkPanic dumps the stack of a work panic (rate limited) and converts it to the caller's error.
fn report_deadline_work_panic<V>(panic_payload: &(dyn std::any::Any + Send)) -> Ioret<V> {
    // Only the first few stacks are dumped. The panic is by
    // definition reachable from untrusted input, so writing a full
    // stack per occurrence would trade a node kill for unbounded
    // log amplification - one small request each. The error below
    // is returned every time regardless, so the caller's own
    // (rate-limited) logging still sees each occurrence.
    let message = if let Some(text) = panic_payload.downcast_ref::<&str>() {
        text.to_string()
    } else if let Some(text) = panic_payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic".to_string()
    };
    if DEADLINE_WORK_PANICS.fetch_add(1, Ordering::SeqCst) + 1 <= MAX_DEADLINE_WORK_PANIC_STACKS {
        eprintln!("panic in deadline-bounded work: {}\n{}\n", message, std::backtrace::Backtrace::force_capture());
    }
    Ioret { val: None, err: Some(anyhow!("panic in deadline-bounded work: {}", message)) }
}

// into_result unpacks what the work task sent; a dropped sender means the task was torn down before it answered.
pub(crate) fn into_result<V>(received: std::result::Result<Ioret<V>, tokio::sync::oneshot::error::RecvError>) -> Result<V> {
    match received {
        Ok(received) => match received.err {
            Some(error) => Err(error),
            None => Ok(received.val.unwrap()),
        },
        Err(_) => Err(anyhow!("work finished without a result")),
    }
}

// NewDeadlineWorker constructs a new DeadlineWorker with the given timeout.
// To return values, use the WithDeadline helper instead.
pub fn new_deadline_worker(timeout: Duration) -> DeadlineWorker {
    
    DeadlineWorker { timeout }
}

// NewDeadlineWriter wraps a writer to make it respect given deadline
// value per Write(). If there is a blocking write, the returned Writer
// will return whenever the timer hits (the return values are n=0
// and err=context.DeadlineExceeded.)
pub fn new_deadline_writer(w: Box<dyn IoWriteCloser>, timeout: Duration) -> DeadlineWriter {
    // TODO(port): returned as io.WriteCloser in Go; Write is async here so it cannot impl std::io::Write
    DeadlineWriter { write_closer: Arc::new(parking_lot::Mutex::new(w)), timeout, err: None }
}

// NewSkipReader - creates a SkipReader
pub fn new_skip_reader(reader: Box<dyn Read + Send>, n: i64) -> Box<dyn Read + Send> {
    Box::new(SkipReader { reader: reader, skip_count: n })
}

// Copy is exactly like io.Copy but with reusable buffers.
pub fn copy(destination: &mut dyn Write, source: &mut dyn Read) -> std::io::Result<i64> {
    let mut bufp = O_DIRECT_POOL_MEDIUM.get_value();
    let res = io_copy_buffer(&mut WriterOnly { writer: destination }, source, &mut bufp[..]);
    O_DIRECT_POOL_MEDIUM.put(bufp);
    res
}

// os.SameFile
pub fn os_same_file(fi1: &std::fs::Metadata, fi2: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    fi1.dev() == fi2.dev() && fi1.ino() == fi2.ino()
}

// fi.Mode()
pub fn os_mode(file_info: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    file_info.mode()
}

// SameFile returns if the files are same.
pub fn same_file(fi1: &std::fs::Metadata, fi2: &std::fs::Metadata) -> bool {
    if !os_same_file(fi1, fi2) {
        return false;
    }
    if fi1.modified().ok() != fi2.modified().ok() {
        return false;
    }
    if os_mode(fi1) != os_mode(fi2) {
        return false;
    }
    fi1.len() == fi2.len()
}

// CopyAligned - copies from reader to writer using the aligned input
// buffer, it is expected that input buffer is page aligned to
// 4K page boundaries. Without passing aligned buffer may cause
// this function to return error.
//
// This code is similar in spirit to io.Copy but it is only to be
// used with DIRECT I/O based file descriptor and it is expected that
// input writer *os.File not a generic io.Writer. Make sure to have
// the file opened for writes with syscall.O_DIRECT flag.
pub fn copy_aligned(w: &mut dyn Write, reader: &mut dyn Read, aligned_buf: &mut [u8], total_size: i64, file: &std::fs::File) -> Result<i64> {
    copy_with_alignment(w, reader, aligned_buf, total_size, &mut || disk::disable_direct_io(file))
}

// copyAligned is CopyAligned with the "turn O_DIRECT off before the unaligned tail" step passed in.
pub fn copy_with_alignment(
    w: &mut dyn Write,
    reader: &mut dyn Read,
    aligned_buf: &mut [u8],
    total_size: i64,
    disable_direct_io: &mut dyn FnMut() -> Result<()>,
) -> Result<i64> {
    if total_size == 0 {
        return Ok(0);
    }

    let mut written: i64 = 0;
    loop {
        let (buffer, eof) = read_chunk(reader, aligned_buf, total_size, written)?;
        let ChunkWrite { nw, err } = write_chunk(w, buffer, disable_direct_io)?;
        if nw > 0 {
            written += nw;
        }

        if let Some(error) = err {
            return Err(error.into());
        }

        if nw != buffer.len() as i64 {
            return Err(anyhow!("short write")); // io.ErrShortWrite
        }

        if written == total_size {
            // we have written the entire stream, return right here.
            return Ok(written);
        }

        if eof {
            // We reached EOF prematurely but we did not write everything
            // that we promised that we would write (an unknown size, total_size < 0, just ends here).
            if total_size > 0 {
                return Err(anyhow!("unexpected EOF")); // io.ErrUnexpectedEOF
            }
            return Ok(written);
        }
    }
}
