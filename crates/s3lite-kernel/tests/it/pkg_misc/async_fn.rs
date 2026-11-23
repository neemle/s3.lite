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
use crate::pkg_misc::fut::Fut;

pub(super) type AsyncFn = Box<dyn FnOnce() -> Fut + Send>;
