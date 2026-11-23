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
use crate::internal::ioutil::ioutil::copy_deadline::io_read_full;
use crate::internal::ioutil::ioutil::constants::DIRECTIO_ALIGN_SIZE;
use crate::internal::ioutil::ioutil::chunk_write::ChunkWrite;

/// Reads the next chunk (at most the bytes still promised) into `alignedBuf`; the flag tells that EOF was hit.
pub(super) fn read_chunk<'a>(reader: &mut dyn Read, aligned_buf: &'a mut [u8], total_size: i64, written: i64) -> Result<(&'a [u8], bool)> {
    let mut buffer: &mut [u8] = aligned_buf;
    if total_size > 0 {
        let remaining = total_size - written;
        if remaining < buffer.len() as i64 {
            buffer = &mut buffer[..remaining as usize];
        }
    }

    let (nr, error) = io_read_full(reader, buffer);
    let eof = matches!(&error, Some(read_error) if read_error.kind() == std::io::ErrorKind::UnexpectedEof);
    if let Some(read_error) = error
        && !eof
    {
        return Err(read_error.into());
    }
    Ok((&buffer[..nr], eof))
}

/// Writes one buffer: the aligned head with the O_DIRECT fd as is, the unaligned tail after turning O_DIRECT off.
pub(super) fn write_chunk(w: &mut dyn Write, buffer: &[u8], disable_direct_io: &mut dyn FnMut() -> Result<()>) -> Result<ChunkWrite> {
    let remain = buffer.len() % DIRECTIO_ALIGN_SIZE;
    if remain == 0 {
        // buf is aligned for directio write()
        return Ok(match w.write(buffer) {
            Ok(n) => ChunkWrite { nw: n as i64, err: None },
            Err(error) => ChunkWrite { nw: 0, err: Some(error) },
        });
    }
    let mut nw: i64 = if remain < buffer.len() { w.write(&buffer[..buffer.len() - remain])? as i64 } else { 0 };

    // Disable O_DIRECT on fd's on unaligned buffer
    // perform an amortized Fdatasync(fd) on the fd at
    // the end, this is performed by the caller before
    // closing 'w'.
    disable_direct_io()?;

    // buf is not aligned, hence use writeUnaligned()
    // for the remainder
    let mut err: Option<std::io::Error> = None;
    match w.write(&buffer[buffer.len() - remain..]) {
        Ok(un) => nw += un as i64,
        Err(error) => err = Some(error),
    }
    Ok(ChunkWrite { nw, err })
}

// SafeClose safely closes any channel of any type
pub fn safe_close<T>(sender: Option<tokio::sync::mpsc::Sender<T>>) {
    if let Some(sender) = sender {
        drop(sender); // close(c)
        return;
    }
    // Print stack to check who is sending `c` as `nil`
    // without crashing the server.
    eprintln!("{}", std::backtrace::Backtrace::force_capture()); // debug.PrintStack()
}
