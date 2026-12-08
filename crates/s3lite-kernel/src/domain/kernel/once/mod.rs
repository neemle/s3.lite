//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod init;
pub use init::*;
mod singleton;
pub use singleton::*;
