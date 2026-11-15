//! vendor shim `os` (owner: G1): what is left of the Go `os` package over std::fs, after the functions nobody called
//! were deleted and `FileMode` moved to `s3lite_sysio::fsmode`.
//!
//! * `File` (newtype over `std::fs::File`, `Deref<Target = std::fs::File>`, `Close()` marks closed, the descriptor is
//!   released on drop) and `FileInfo` (a concrete struct, NOT an interface: `Arc<dyn os::FileInfo>` in
//!   sftp_server_driver cannot be expressed -- use `Arc<os::FileInfo>` there).
//! * `PathError`, `LinkError` and the sentinel errors. Functions return `crate::prelude::Result`; I/O failures are
//!   wrapped in `PathError` so that `errors::Is(&err, &os::ErrNotExist)` / `os::IsNotExist(&err)` work through the chain.
//! * `O_*` flags use the libc values on unix (Linux numbering elsewhere); unknown bits are passed through to open(2)
//!   as custom flags (O_DIRECT, O_DSYNC, ...).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
mod errors;
mod file;
mod file_info;
pub use errors::*;
pub use file::*;
pub use file_info::*;

pub use flags::*;
