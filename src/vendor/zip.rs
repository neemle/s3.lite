//! Root facade of the gostd `vendor::zip` shim: `FileInfo` for the admin handlers' in-memory profile file stays on this
//! side because `dummyFileInfo` belongs to `cmd` (trait is the gostd one, the type is local).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
pub use s3lite_gostd::vendor::zip::*;

impl FileInfo for crate::cmd::dummyFileInfo {
    fn Name(&self) -> String { self.name.clone() }
    fn Size(&self) -> i64 { self.size }
    fn Mode(&self) -> u32 { u32::from(self.mode.clone()) }
    fn ModTime(&self) -> Timestamp { self.modTime }
    fn IsDir(&self) -> bool { self.isDir }
}
