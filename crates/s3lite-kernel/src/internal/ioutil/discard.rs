//! PORT OF go-src/internal/ioutil/discard.go (40 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::{Read, Write};

// Discard is just like io.Discard without the io.ReaderFrom compatible
// implementation which is buggy on NUMA systems, we have to use a simpler
// io.Writer implementation alone avoids also unnecessary buffer copies,
// and as such incurred latencies.
pub static Discard: discard = discard;

// discard is /dev/null for Golang.
#[derive(Clone, Copy)]
pub struct discard;

impl discard {
    pub fn Write(&self, p: &[u8]) -> std::io::Result<usize> {
        Ok(p.len())
    }
}

impl Write for discard {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        Ok(p.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl IoWriter for discard {}

s3lite_gostd::impl_io_Writer_std!(discard);

// DiscardReader discarded reader
pub fn DiscardReader(r: &mut dyn Read) {
    let mut d = Discard;
    let _ = Copy(&mut d, r);
}
