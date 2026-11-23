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
use crate::internal::ioutil::ioutil::constants::{O_DIRECT_POOL_SMALL, SMALL_BLOCK};

// SkipReader skips a given number of bytes and then returns all
// remaining data.
pub(crate) struct SkipReader {
    pub reader: Box<dyn Read + Send>,

    pub skip_count: i64,
}

impl SkipReader {
pub fn read_into(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let length = buffer.len() as i64;
        if length == 0 {
            return Ok(0);
        }
        if self.skip_count > 0 && !self.skip_leading(buffer, length)? {
            return Ok(0);
        }
        self.reader.read(buffer)
    }

/// Discards the first `skipCount` bytes, reading through `p` (or a pooled buffer when `p` is tiny).
    /// Returns false when the stream ended before the skip was done.
    fn skip_leading(&mut self, buffer: &mut [u8], mut length: i64) -> std::io::Result<bool> {
        let mut temporary: Option<Box<disk::AlignedBuf>> = None;
        if self.skip_count > length && length < SMALL_BLOCK as i64 {
            // We may get a very small buffer, so we grab a temporary buffer.
            let bufp = O_DIRECT_POOL_SMALL.get_value();
            length = bufp.len() as i64;
            temporary = Some(bufp);
        }
        let res = self.discard(buffer, length, &mut temporary);
        if let Some(scratch) = temporary.take() {
            O_DIRECT_POOL_SMALL.put(scratch);
        }
        res
    }

fn discard(&mut self, buffer: &mut [u8], mut length: i64, temporary: &mut Option<Box<disk::AlignedBuf>>) -> std::io::Result<bool> {
        while self.skip_count > 0 {
            if length > self.skip_count {
                length = self.skip_count;
            }
            let n = match temporary.as_mut() {
                Some(scratch) => self.reader.read(&mut scratch[..length as usize])?,
                None => self.reader.read(&mut buffer[..length as usize])?,
            };
            if n == 0 {
                // io.EOF
                return Ok(false);
            }
            self.skip_count -= n as i64;
        }
        Ok(true)
    }
}

impl Read for SkipReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.read_into(buffer)
    }
}
