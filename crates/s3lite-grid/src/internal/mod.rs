//! Go package `internal`: only `internal/grid` lives here. The other names are private seams (technique E1 of the
//! workspace split) that let the moved files keep their `crate::internal::..` paths.
pub mod grid;

pub(crate) use s3lite_dsync as dsync;
pub(crate) use s3lite_hash::internal::hash;
pub(crate) use s3lite_http::internal::{deadlineconn, http};
pub(crate) use s3lite_kernel::domain::kernel::{bpool, pubsub};
pub(crate) use s3lite_kernel::internal::{bucket, ioutil};
pub(crate) use s3lite_logger::internal::logger;
