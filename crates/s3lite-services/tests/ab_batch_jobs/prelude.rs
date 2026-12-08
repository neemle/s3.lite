//! The names the tests of this binary share (the services' cmd namespace does not re-export the lower crates).
pub use anyhow::{Error, Result, anyhow};
pub use s3lite_ports::cmd::*;
pub use s3lite_services::cmd::*;
#[allow(unused_imports)] // not every binary that includes this prelude needs it
pub use s3lite_types::cmd::*;
