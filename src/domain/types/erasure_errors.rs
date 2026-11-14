//! PORT OF go-src/cmd/erasure-errors.go (29 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::errors;
use once_cell::sync::Lazy;

// errErasureReadQuorum - did not meet read quorum.
pub static errErasureReadQuorum: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Read failed. Insufficient number of drives online");

// errErasureWriteQuorum - did not meet write quorum.
pub static errErasureWriteQuorum: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Write failed. Insufficient number of drives online");

// errNoHealRequired - returned when healing is attempted on a previously healed disks.
pub static errNoHealRequired: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("No healing is required");
