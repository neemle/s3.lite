//! vendor shim `console_api` (owner: G4) -- stand-in for github.com/minio/console/api.
//! Same Go package as `vendor::consoleapi` (owner G4a): re-exported so both aliases name the same types.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use crate::vendor::consoleapi::*;
