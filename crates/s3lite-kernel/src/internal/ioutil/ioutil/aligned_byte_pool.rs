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

// Default r/w block size for normal objects.

// AlignedBytePool is a pool of fixed size aligned blocks
pub struct AlignedBytePool {
    pub size: usize,
    pub pool: bpool::Pool<Box<disk::AlignedBuf>>,
}

impl AlignedBytePool {
// Get a block.
    pub fn get_value(&self) -> Box<disk::AlignedBuf> {
        self.pool.get_value()
    }

// Put a block.
    pub fn put(&self, pb: Box<disk::AlignedBuf>) {
        if pb.len() == self.size {
            self.pool.put(pb);
        }
    }
}
