use rand::Rng;
use std::sync::Arc;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use s3lite_kernel::domain::kernel::units;

// Reader to read random data.
pub struct NetperfReader {
    pub bytes_sent: AtomicU64,
    pub eof: tokio_util::sync::CancellationToken, // chan struct{}, closed to signal EOF
    pub buf: Vec<u8>,
}

impl NetperfReader {
    /// A reader over a buffer of random data.
    pub fn random() -> Arc<NetperfReader> {
        let mut buf = vec![0u8; 128 * units::KIB as usize];
        rand::rng().fill_bytes(&mut buf);
        Arc::new(NetperfReader { bytes_sent: AtomicU64::new(0), eof: tokio_util::sync::CancellationToken::new(), buf })
    }

    pub fn read_into(&self, bytes: &mut [u8]) -> std::io::Result<usize> {
        if self.eof.is_cancelled() {
            return Ok(0); // io.EOF
        }
        let count = std::cmp::min(bytes.len(), self.buf.len());
        bytes[..count].copy_from_slice(&self.buf[..count]);
        self.bytes_sent.fetch_add(count as u64, Ordering::SeqCst);
        Ok(count)
    }
}

impl Read for &NetperfReader {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        NetperfReader::read_into(self, bytes)
    }
}

#[cfg(test)]
#[path = "netperf_reader_tests.rs"]
mod netperf_reader_tests;
