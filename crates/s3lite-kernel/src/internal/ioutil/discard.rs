//! PORT OF go-src/internal/ioutil/discard.go (40 lines)
#![warn(unused_must_use)]
use crate::internal::ioutil::discard;
use crate::internal::ioutil::ioutil::{IoWriter, copy};
use base64::Engine as _;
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
    pub fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize> {
        Ok(buffer.len())
    }
}

impl Write for Discard {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        Ok(buffer.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl IoWriter for Discard {}

// DiscardReader discarded reader
pub fn discard_reader(reader: &mut dyn Read) {
    let mut discard = DISCARD;
    let _ = copy(&mut discard, reader);
}
