//! The reference package `internal`: the s3select engine plus the consumed lower-crate modules under their
//! old names.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_config::internal::config;
pub(crate) use s3lite_kernel::domain::kernel::bpool;
pub(crate) use s3lite_kernel::internal::ioutil;
pub mod s3select;

/// Where the engine writes the event-stream frames (the body of the response): every frame is written and flushed.
pub type ResponseSink = Box<dyn std::io::Write + Send>;
