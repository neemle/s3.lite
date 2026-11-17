//! vendor shim `console` (owner: G4) -- stand-in for console (only `console/api.Server`
//! is referenced as `vendor::console::api::Server`; the rest of the Console lives in `consoleapi`).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;

/// console/api
pub mod api {
    // TODO(port): single definition lives in the consoleapi shim; re-exported so that
    // `globalConsoleSrv` (cmd/globals) and `consoleapi::Server` (cmd/common_main) are the same type.
    pub use crate::shims::consoleapi::Server;
}
