//! vendor shim `console_operations` (owner: G4) -- stand-in for github.com/minio/console/api/operations.
//! The embedded MinIO Console web UI/API has no Rust counterpart (TODO(port)).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// Logger callback type: `func(string, ...interface{})`.
pub type LoggerFn = Box<dyn Fn(&str, &[&dyn std::fmt::Display]) + Send + Sync>;

/// ConsoleAPI the console API (swagger-generated operations registry).
pub struct ConsoleAPI {
    /// Logger is a logger for logging API actions (defaults to a stderr-style printer).
    pub Logger: LoggerFn,
    /// The loaded swagger spec document (type owned by the `loads` shim; kept opaque here).
    pub spec: Option<Box<dyn std::any::Any + Send + Sync>>,
}

/// NewConsoleAPI creates a new Console instance from the given spec document.
pub fn NewConsoleAPI<T: Send + Sync + 'static>(spec: T) -> ConsoleAPI {
    ConsoleAPI {
        Logger: Box::new(|_msg: &str, _args: &[&dyn std::fmt::Display]| {}),
        spec: Some(Box::new(spec)),
    }
}

impl ConsoleAPI {
    /// Serve creates a http handler to serve the API over HTTP.
    pub fn Serve(&self) -> Result<()> {
        // The embedded console web UI is not served by this build (src/console is out of scope of this port).
        Err(anyhow!("operations.ConsoleAPI.Serve: the console HTTP handler is not available in this build"))
    }
}
