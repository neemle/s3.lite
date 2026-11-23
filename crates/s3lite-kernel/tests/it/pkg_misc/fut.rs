use s3lite_kernel::domain::kernel::dynamic_timeouts::*;
use std::io::Error as IoError;
use anyhow::anyhow;
use s3lite_kernel::internal::net::{NetDevLine, get_interface_net_stats};
use s3lite_kernel::pkg::os;
use s3lite_kernel::pkg::sync::errgroup;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

// ---- errgroup ----

// Tasks are passed as boxed trait objects so that each `GroupTask` impl and `Group::Go` is exercised through a single
// instantiation covering all of its branches.
pub(super) type Fut = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>;
