use anyhow::anyhow;
use s3lite_kernel::domain::kernel::cachevalue::{AsyncUpdateFn, Opts, new, new_from_func};
use s3lite_kernel::domain::kernel::{amztime, net, parse, pathx};
use s3lite_kernel::internal::bucket::bandwidth::new_bucket_measurement;
use s3lite_kernel::internal::ioutil::{IoPipeWriter, io_pipe, os_same_file};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A value that serializes to a text with a character Go escapes, or refuses to.
pub(super) struct Flaky {
    pub(super) refuses: bool,
}

impl serde::Serialize for Flaky {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.refuses {
            return Err(serde::ser::Error::custom("no way"));
        }
        serializer.serialize_str("a<b")
    }
}
