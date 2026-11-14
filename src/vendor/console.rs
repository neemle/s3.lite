//! vendor shim `console` (owner: G4) -- stand-in for github.com/minio/console (only `console/api.Server`
//! is referenced as `vendor::console::api::Server`; the rest of the Console lives in `consoleapi`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// github.com/minio/console/api
pub mod api {
    // TODO(port): single definition lives in the consoleapi shim; re-exported so that
    // `globalConsoleSrv` (cmd/globals) and `consoleapi::Server` (cmd/common_main) are the same type.
    pub use crate::vendor::consoleapi::Server;
}
