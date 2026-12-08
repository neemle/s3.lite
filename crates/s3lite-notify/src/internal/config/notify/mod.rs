//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod config;
pub use config::*;
mod help;
pub use help::*;
mod legacy;
pub use legacy::*;
mod parse;
pub use parse::*;
