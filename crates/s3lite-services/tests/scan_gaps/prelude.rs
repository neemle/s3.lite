//! The names the tests of this binary share (the cmd namespace of the services does not re-export the lower crates).
pub use anyhow::Result;
pub use s3lite_ports::cmd::*;
pub use s3lite_services::cmd::*;
pub use s3lite_types::cmd::*;
pub use s3lite_types::reloc::reserved::*;
