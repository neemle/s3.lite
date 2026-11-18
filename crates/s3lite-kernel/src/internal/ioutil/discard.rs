//! PORT OF go-src/internal/ioutil/discard.go (40 lines)
#![warn(unused_must_use)]
use super::*;
use std::io::{Read, Write};

// Discard is just like io.Discard without the io.ReaderFrom compatible
// implementation which is buggy on NUMA systems, we have to use a simpler
// io.Writer implementation alone avoids also unnecessary buffer copies,
// and as such incurred latencies.
pub static DISCARD: Discard = Discard;

// discard is /dev/null for Golang.
#[derive(Clone, Copy)]
pub struct Discard;

impl Discard {
    pub fn write_from(&self, p: &[u8]) -> std::io::Result<usize> {
        Ok(p.len())
    }
}

impl Write for Discard {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        Ok(p.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl IoWriter for Discard {}

// DiscardReader discarded reader
pub fn discard_reader(r: &mut dyn Read) {
    let mut d = DISCARD;
    let _ = copy(&mut d, r);
}
