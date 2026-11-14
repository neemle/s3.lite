//! pkg shim `randreader` (owner: G5) -- pkg/randreader
//! An infinite, fast, non-cryptographic pseudo-random byte reader.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::io::Read;

/// Reader is an infinite random byte stream (xorshift64*).
#[derive(Debug, Clone)]
pub struct Reader {
    state: u64,
}

impl Reader {
    fn next(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
}

/// New returns a new random reader, seeded from the system.
pub fn New() -> Reader {
    use rand::RngCore;
    NewSeeded(rand::thread_rng().next_u64())
}

/// NewSeeded returns a reader that produces the same byte stream for the same seed (a zero seed, which would
/// make the generator stick at zero, is replaced by a fixed constant).
pub fn NewSeeded(seed: u64) -> Reader {
    Reader { state: if seed == 0 { 0x9E3779B97F4A7C15 } else { seed } }
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut chunks = buf.chunks_exact_mut(8);
        for c in &mut chunks {
            c.copy_from_slice(&self.next().to_le_bytes());
        }
        let rem = chunks.into_remainder();
        if !rem.is_empty() {
            let b = self.next().to_le_bytes();
            let n = rem.len();
            rem.copy_from_slice(&b[..n]);
        }
        Ok(buf.len())
    }
}

impl tokio::io::AsyncRead for Reader {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let n = buf.remaining();
        let mut tmp = vec![0u8; n];
        let _ = Read::read(&mut *self, &mut tmp);
        buf.put_slice(&tmp);
        std::task::Poll::Ready(Ok(()))
    }
}
