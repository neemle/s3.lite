//! PORT OF go-src/internal/dsync/locker.go (67 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

pub use crate::ports::locking::NetLocker;
