//! Go package `internal/ioutil`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

#[cfg(unix)]
mod append_file_nix;
#[cfg(unix)]
pub use append_file_nix::*;
#[cfg(windows)]
mod append_file_windows;
#[cfg(windows)]
pub use append_file_windows::*;
#[allow(hidden_glob_reexports)] // the unit struct `discard` is re-exported by the glob; its module name is private
mod discard;
pub use discard::*;
mod hardlimitreader;
pub use hardlimitreader::*;
mod ioutil;
pub use ioutil::*;
mod read_file;
pub use read_file::*;
mod read_file_noatime_notsupported;
pub use read_file_noatime_notsupported::*;
mod read_file_noatime_supported;
pub use read_file_noatime_supported::*;
mod wait_pipe;
pub use wait_pipe::*;
#[cfg(test)]
mod tests;
