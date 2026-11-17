//! Go package `internal/ioutil`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod append_file_nix;
pub use append_file_nix::*;
#[expect(
    hidden_glob_reexports,
    reason = "the unit struct `discard` is re-exported by the glob; its module name is private"
)]
mod discard;
pub use discard::*;
mod hardlimitreader;
pub use hardlimitreader::*;
mod ioutil;
pub use ioutil::*;
mod read_file;
pub use read_file::*;
mod read_file_noatime_supported;
pub use read_file_noatime_supported::*;
mod wait_pipe;
pub use wait_pipe::*;
#[cfg(test)]
mod tests;
