//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod etag;
pub use etag::*;
mod reader;
pub use reader::*;
