use crate::prelude::Result;
use std::io::Read;
use crate::internal::ioutil::IoCloser;

// ---- stand-ins for the reference net/http types used by this package ----

/// NopCloser - io.NopCloser
pub struct NopCloser<R>(pub R);

impl<R: Read> Read for NopCloser<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl<R> IoCloser for NopCloser<R> {
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}
