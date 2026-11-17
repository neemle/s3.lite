//! vendor shim `console_api` (owner: G4) -- stand-in for console/api.
//! Same Go package as `vendor::consoleapi` (owner G4a): re-exported so both aliases name the same types.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use crate::shims::consoleapi::*;
