//! pkg shim `randreader` (owner: G5) -- pkg/randreader
//! An infinite, fast, non-cryptographic pseudo-random byte reader.
#![warn(unused_must_use)]
use std::io::Read;

#[cfg(test)]
#[path = "randreader_tests.rs"]
mod tests;

/// Reader is an infinite random byte stream (xorshift64*).
#[derive(Debug, Clone)]
pub struct Reader {
    state: u64,
    pending: [u8; 8],
    pending_offset: usize,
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
pub fn new() -> Reader {
    use rand::Rng;
    new_seeded(rand::rng().next_u64())
}

/// NewSeeded returns a reader that produces the same byte stream for the same seed (a zero seed, which would
/// make the generator stick at zero, is replaced by a fixed constant).
pub fn new_seeded(seed: u64) -> Reader {
    Reader { state: if seed == 0 { 0x9E3779B97F4A7C15 } else { seed }, pending: [0; 8], pending_offset: 8 }
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let len = buffer.len();
        let unread = &self.pending[self.pending_offset..];
        let consumed = unread.len().min(len);
        let (prefix, buffer) = buffer.split_at_mut(consumed);
        prefix.copy_from_slice(&unread[..consumed]);
        self.pending_offset += consumed;

        let mut chunks = buffer.chunks_exact_mut(8);
        for chunk in &mut chunks {
            chunk.copy_from_slice(&self.next().to_le_bytes());
        }
        let rem = chunks.into_remainder();
        if !rem.is_empty() {
            self.pending = self.next().to_le_bytes();
            self.pending_offset = rem.len();
            rem.copy_from_slice(&self.pending[..self.pending_offset]);
        }
        Ok(len)
    }
}

impl tokio::io::AsyncRead for Reader {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let n = buffer.remaining();
        let mut temporary = vec![0u8; n];
        let _ = Read::read(&mut *self, &mut temporary);
        buffer.put_slice(&temporary);
        std::task::Poll::Ready(Ok(()))
    }
}
