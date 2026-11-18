//! Reading a length that was announced by the data itself (a peer, a file header, a stream).
//!
//! `vec![0; announced]` followed by `read_exact` reserves what the sender claims before a single byte has arrived, so a
//! five byte hostile header can abort the process or exhaust memory. These helpers grow the buffer only as bytes
//! really arrive, so the memory used is proportional to the data that was actually delivered.
use std::io::{self, Read};

/// First reservation of `read_exact_vec`; the buffer then doubles as data arrives.
const FIRST_RESERVE: usize = 16 * 1024;

/// Exactly `n` bytes of `r`. A stream that ends earlier is `UnexpectedEof` (and nothing was sized from `n`); a
/// legitimate `n` costs a few doublings of the buffer at most.
pub fn read_exact_vec<R: Read + ?Sized>(reader: &mut R, n: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(n.min(FIRST_RESERVE));
    let got = reader.take(n as u64).read_to_end(&mut out)?;
    if got < n {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    }
    Ok(out)
}

/// Reads and drops exactly `n` bytes of `r` through a small fixed buffer (`UnexpectedEof` if the stream is shorter).
pub fn skip_exact<R: Read + ?Sized>(reader: &mut R, n: u64) -> io::Result<()> {
    let copied = io::copy(&mut reader.take(n), &mut io::sink())?;
    if copied < n {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    }
    Ok(())
}
