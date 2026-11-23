use anyhow::anyhow;
use s3lite_kernel::domain::kernel::cachevalue::{AsyncUpdateFn, Opts, new, new_from_func};
use s3lite_kernel::domain::kernel::{amztime, net, parse, pathx};
use s3lite_kernel::internal::bucket::bandwidth::new_bucket_measurement;
use s3lite_kernel::internal::ioutil::{IoPipeWriter, io_pipe, os_same_file};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A writer that accepts `budget` writes and fails the next one.
pub(super) struct FailingWriter {
    pub(super) budget: usize,
}

impl std::io::Write for FailingWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.budget == 0 {
            return Err(std::io::Error::other("sink failed"));
        }
        self.budget -= 1;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
