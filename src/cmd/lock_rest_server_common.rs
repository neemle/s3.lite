//! PORT OF go-src/cmd/lock-rest-server-common.go (28 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

pub static errLockConflict: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("lock conflict");
pub static errLockNotInitialized: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("lock not initialized");
pub static errLockNotFound: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("lock not found");
