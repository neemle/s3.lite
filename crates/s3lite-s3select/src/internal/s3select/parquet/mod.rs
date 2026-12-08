//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod args;
pub(crate) use args::*;
mod errors;
mod reader;
pub(crate) use reader::*;
