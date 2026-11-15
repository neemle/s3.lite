//! Shared imports for the moved files (the subset of the root prelude this crate needs).
#![allow(unused_imports)]
pub use anyhow::{anyhow, bail};
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
