//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod args;
pub(crate) use args::*;
mod errors;
mod preader;
pub(crate) use preader::*;
mod reader;
pub(crate) use reader::*;
mod record;
pub(crate) use record::*;
