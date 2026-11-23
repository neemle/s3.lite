use anyhow::anyhow;
use s3lite_kernel::domain::kernel::cachevalue::{AsyncUpdateFn, Opts, new, new_from_func};
use s3lite_kernel::domain::kernel::{amztime, net, parse, pathx};
use s3lite_kernel::internal::bucket::bandwidth::new_bucket_measurement;
use s3lite_kernel::internal::ioutil::{IoPipeWriter, io_pipe, os_same_file};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) type WriteHandle = std::thread::JoinHandle<std::io::Result<usize>>;
