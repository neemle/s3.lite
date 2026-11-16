//! vendor shim `io` -- what is left of Go's `io`: the sync closer/seeker traits the ioutil helpers are built on.
//!
//! Readers are `tokio::io::AsyncRead` (`Box<dyn AsyncRead + Send + Unpin>`; blocking `std::io::Read` sources go
//! through `s3lite_rt::io::BlockingRead`, limits are `take`, full reads `read_exact` / `s3lite_rt::io::read_full_or_end`).
//! Writers are `tokio::io::AsyncWrite` (blocking `std::io::Write` sinks go through `s3lite_rt::io::BlockingWrite`,
//! copies are `tokio::io::copy` / `s3lite_rt::io::copy_n`, pipes are `s3lite_rt::io::pipe`). The end of a stream is `Ok(0)`.
//! * `ReadCloser` is a *sync* `&self` trait (simdj::safeCloser and the S2 compress stream implement it that way);
//!   `ReadSeekCloser` is `std::io::Read + ioutil::IoCloser + Seek`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// Seek whence values (io.SeekStart / SeekCurrent / SeekEnd).
pub const SeekStart: i32 = 0;
pub const SeekCurrent: i32 = 1;
pub const SeekEnd: i32 = 2;

/// io.ReadCloser (sync, `&self`: safe to Close while another thread is Reading).
pub trait ReadCloser: Send + Sync {
    fn Read(&self, p: &mut [u8]) -> Result<usize>;
    fn Close(&self) -> Result<()>;
}

/// io.Closer (the Rust-side stand-in the ioutil helpers are built on; re-exported by `internal::ioutil`).
pub trait IoCloser {
    fn Close(&mut self) -> Result<()>;
}

/// io.ReadSeekCloser
pub trait ReadSeekCloser: std::io::Read + IoCloser + Send {
    fn Seek(&mut self, offset: i64, whence: i32) -> Result<i64>;
}

/// io.Seeker
pub trait Seeker {
    fn Seek(&mut self, offset: i64, whence: i32) -> Result<i64>;
}
